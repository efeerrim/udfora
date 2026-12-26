//! Pictures, text boxes and other objects that float above the cells of a sheet.

use roxmltree::Node;
use udfora_document::{
    ImageAnchor, ImageElement, Inline, Paragraph, ParagraphStyle, TextAlignment, TextRun,
    TextStyle, UnsupportedElement,
};

use super::findings::{self, Finding, Report};
use super::package::{
    Package, Relationships, attribute, child, elements, integer, is_true, limit, number,
    relation_id,
};
use super::pictures::{PictureStore, Transform};
use super::refs::{Axis, MAX_COLUMNS, MAX_ROWS, cell_name};
use super::sheet::{Sheet, collect_text};
use super::styles::Theme;
use crate::error::Result;

const EMU_PER_POINT: f64 = 12_700.0;
/// Far more objects than any real workbook has; each one costs a lookup and a table split.
const MAX_OBJECTS: usize = 4_096;

pub(super) enum Content {
    Picture(ImageElement),
    Text(Vec<Paragraph>),
    Missing(UnsupportedElement),
}

pub(super) struct Floating {
    pub row: u32,
    pub col: u32,
    /// Last row the object lies on.
    pub last_row: u32,
    /// Distance from the left edge of the anchor column.
    pub inset_pt: f64,
    pub content: Content,
}

pub(super) struct DrawingReader<'a, 'r, 'd> {
    pub package: &'a Package<'a>,
    pub theme: &'a Theme,
    pub pictures: &'r mut PictureStore,
    pub report: &'r mut Report<'d>,
    pub objects_seen: &'r mut usize,
}

/// Position and size of the object that is being read.
#[derive(Clone, Copy)]
struct Frame {
    row: u32,
    col: u32,
    last_row: u32,
    inset_pt: f64,
    /// Size given by the anchor cells, if any.
    size_pt: Option<(f64, f64)>,
    /// Scale that enclosing groups apply to the sizes of their members.
    group_scale: (f64, f64),
}

impl Frame {
    fn place(&self, content: Content) -> Floating {
        Floating {
            row: self.row,
            col: self.col,
            last_row: self.last_row,
            inset_pt: self.inset_pt,
            content,
        }
    }

    fn location(&self) -> String {
        cell_name(self.row, self.col)
    }
}

impl DrawingReader<'_, '_, '_> {
    pub fn read(&mut self, part: &str, sheet: &Sheet) -> Result<Vec<Floating>> {
        let mut found = Vec::new();
        let Some(text) = self.package.text(part)? else {
            self.report.note(&findings::DRAWING_OBJECT, "drawing");
            return Ok(found);
        };
        let xml = self.package.parse(text, part)?;
        let relationships = self.package.relationships(part)?;
        for anchor in elements(xml.root_element()) {
            for anchor in resolve_alternatives(anchor) {
                self.read_anchor(anchor, sheet, &relationships, &mut found)?;
            }
        }
        Ok(found)
    }

    fn read_anchor(
        &mut self,
        anchor: Node<'_, '_>,
        sheet: &Sheet,
        relationships: &Relationships,
        found: &mut Vec<Floating>,
    ) -> Result<()> {
        let point = |name: &str| child(anchor, name).map(|n| CellPoint::read(n, sheet));
        let from = point("from").unwrap_or_default();
        let to = point("to");
        let anchored_size = to.as_ref().map(|to| (to.x - from.x, to.y - from.y));
        let fixed_size = child(anchor, "ext").and_then(size_of);
        let frame = Frame {
            row: from.row,
            col: from.col,
            last_row: to.map_or(from.row, |to| to.row),
            inset_pt: from.inset_pt,
            size_pt: anchored_size.or(fixed_size).filter(is_drawable),
            group_scale: (1.0, 1.0),
        };
        if child(anchor, "clientData")
            .is_some_and(|c| matches!(c.attribute("fPrintsWithSheet"), Some("0" | "false")))
        {
            self.report
                .note(&findings::OBJECT_NOT_PRINTED, &frame.location());
            return Ok(());
        }
        for node in elements(anchor) {
            if matches!(
                node.tag_name().name(),
                "from" | "to" | "ext" | "pos" | "clientData"
            ) {
                continue;
            }
            for object in resolve_alternatives(node) {
                self.read_object(object, frame, relationships, found)?;
            }
        }
        Ok(())
    }

    fn read_object(
        &mut self,
        object: Node<'_, '_>,
        frame: Frame,
        relationships: &Relationships,
        found: &mut Vec<Floating>,
    ) -> Result<()> {
        *self.objects_seen += 1;
        if *self.objects_seen > MAX_OBJECTS {
            return Err(limit("XLSX workbook contains too many drawing objects"));
        }
        let properties = elements(object)
            .find(|n| n.tag_name().name().starts_with("nv"))
            .and_then(|n| child(n, "cNvPr"));
        if properties.is_some_and(|p| is_true(p, "hidden")) {
            self.report
                .note(&findings::OBJECT_NOT_PRINTED, &frame.location());
            return Ok(());
        }
        if properties.is_some_and(|p| child(p, "hlinkClick").is_some()) {
            self.report.note(&findings::LINK_DROPPED, &frame.location());
        }
        match object.tag_name().name() {
            "pic" => {
                let alt_text = properties
                    .and_then(|p| p.attribute("descr"))
                    .filter(|d| !d.trim().is_empty())
                    .map(str::to_string);
                self.read_picture(object, frame, relationships, alt_text, found)
            }
            "sp" | "cxnSp" => {
                let paragraphs = child(object, "txBody")
                    .map(|body| self.read_text(body))
                    .unwrap_or_default();
                if paragraphs.iter().any(|p| !p.plain_text().trim().is_empty()) {
                    self.report.note(&findings::TEXT_BOX, &frame.location());
                    found.push(frame.place(Content::Text(paragraphs)));
                } else {
                    self.missing(&findings::SHAPE_WITHOUT_TEXT, object, frame, found);
                }
                Ok(())
            }
            "grpSp" => {
                let mut inner = frame;
                if let Some(xfrm) = child(object, "grpSpPr").and_then(|p| child(p, "xfrm"))
                    && let (Some(outer), Some(own)) = (
                        child(xfrm, "ext").and_then(size_of),
                        child(xfrm, "chExt").and_then(size_of),
                    )
                    && is_drawable(&own)
                {
                    inner.group_scale.0 *= outer.0 / own.0;
                    inner.group_scale.1 *= outer.1 / own.1;
                }
                inner.size_pt = None;
                for member in elements(object) {
                    if matches!(member.tag_name().name(), "nvGrpSpPr" | "grpSpPr" | "extLst") {
                        continue;
                    }
                    for member in resolve_alternatives(member) {
                        self.read_object(member, inner, relationships, found)?;
                    }
                }
                Ok(())
            }
            "graphicFrame" => {
                let uri = child(object, "graphic")
                    .and_then(|g| child(g, "graphicData"))
                    .and_then(|d| d.attribute("uri"))
                    .unwrap_or_default();
                let finding = if uri.contains("chart") {
                    &findings::CHART
                } else if uri.contains("diagram") {
                    &findings::DIAGRAM
                } else {
                    &findings::DRAWING_OBJECT
                };
                self.missing(finding, object, frame, found);
                Ok(())
            }
            _ => {
                self.missing(&findings::DRAWING_OBJECT, object, frame, found);
                Ok(())
            }
        }
    }

    fn missing(
        &mut self,
        finding: &'static Finding,
        object: Node<'_, '_>,
        frame: Frame,
        found: &mut Vec<Floating>,
    ) {
        self.report.note(finding, &frame.location());
        found.push(frame.place(Content::Missing(UnsupportedElement {
            source_tag: format!("xdr:{}", object.tag_name().name()),
            reason: "not representable in UDF".to_string(),
            fallback_text: None,
        })));
    }

    fn read_picture(
        &mut self,
        object: Node<'_, '_>,
        frame: Frame,
        relationships: &Relationships,
        alt_text: Option<String>,
        found: &mut Vec<Floating>,
    ) -> Result<()> {
        let fill = child(object, "blipFill");
        let blip = fill.and_then(|f| child(f, "blip"));
        let relation = blip
            .and_then(|b| relation_id(b, "embed").or_else(|| relation_id(b, "link")))
            .and_then(|id| relationships.get(id));
        let Some(relation) = relation else {
            self.missing(&findings::PICTURE_MISSING, object, frame, found);
            return Ok(());
        };
        if relation.external {
            self.missing(&findings::PICTURE_EXTERNAL, object, frame, found);
            return Ok(());
        }
        let has_effects = blip
            .into_iter()
            .flat_map(elements)
            .any(|e| e.tag_name().name() != "extLst");

        let xfrm = child(object, "spPr").and_then(|p| child(p, "xfrm"));
        let degrees = xfrm
            .and_then(|x| number(x, "rot"))
            .map_or(0.0, |r| (r / 60_000.0).rem_euclid(360.0));
        let quarter_turns = (degrees / 90.0).round();
        if has_effects || (degrees - quarter_turns * 90.0).abs() > 1.0 {
            self.report
                .note(&findings::PICTURE_EFFECTS, &frame.location());
        }
        let crop = fill.and_then(|f| child(f, "srcRect"));
        let transform = Transform {
            crop: ["l", "t", "r", "b"].map(|side| {
                crop.and_then(|c| number(c, side))
                    .map_or(0, |v| v.clamp(0.0, 99_000.0) as u32)
            }),
            quarter_turns: quarter_turns as u8 % 4,
            flip_horizontal: xfrm.is_some_and(|x| is_true(x, "flipH")),
            flip_vertical: xfrm.is_some_and(|x| is_true(x, "flipV")),
        };

        let Some(picture) = self
            .pictures
            .load(self.package, &relation.target, transform)?
        else {
            let finding = if self.package.bytes(&relation.target).is_some() {
                &findings::PICTURE_UNSUPPORTED
            } else {
                &findings::PICTURE_MISSING
            };
            self.missing(finding, object, frame, found);
            return Ok(());
        };

        let turned = transform.quarter_turns % 2 == 1;
        let own_size = xfrm
            .and_then(|x| child(x, "ext"))
            .and_then(size_of)
            .map(|(w, h)| (w * frame.group_scale.0, h * frame.group_scale.1))
            .map(|(w, h)| if turned { (h, w) } else { (w, h) })
            .filter(is_drawable);
        // The anchor of a turned picture describes its unturned frame, so its own size wins.
        let size = if turned {
            own_size.or(frame.size_pt)
        } else {
            frame.size_pt.or(own_size)
        };
        let (width_pt, height_pt) = size.unwrap_or((
            f64::from(picture.width) * 0.75,
            f64::from(picture.height) * 0.75,
        ));
        found.push(frame.place(Content::Picture(ImageElement {
            resource_id: picture.id,
            width_pt,
            height_pt,
            anchor: ImageAnchor::Floating {
                horizontal_pt: frame.inset_pt,
                vertical_pt: 0.0,
                wrap_mode: "none".to_string(),
            },
            alt_text,
        })));
        Ok(())
    }

    fn read_text(&self, body: Node<'_, '_>) -> Vec<Paragraph> {
        elements(body)
            .filter(|n| n.tag_name().name() == "p")
            .map(|p| {
                let mut inlines = Vec::new();
                for node in elements(p) {
                    match node.tag_name().name() {
                        "r" | "fld" => {
                            let text = child(node, "t").map(collect_text).unwrap_or_default();
                            if !text.is_empty() {
                                inlines.push(Inline::TextRun(TextRun {
                                    text,
                                    style: child(node, "rPr")
                                        .map(|r| self.run_style(r))
                                        .unwrap_or_default(),
                                }));
                            }
                        }
                        "br" => inlines.push(Inline::LineBreak),
                        _ => {}
                    }
                }
                let alignment = match child(p, "pPr").and_then(|x| x.attribute("algn")) {
                    Some("ctr") => TextAlignment::Center,
                    Some("r") => TextAlignment::Right,
                    Some("just" | "dist") => TextAlignment::Justify,
                    _ => TextAlignment::Left,
                };
                Paragraph {
                    style: ParagraphStyle {
                        alignment: Some(alignment),
                        ..ParagraphStyle::default()
                    },
                    inlines,
                    ..Paragraph::default()
                }
            })
            .collect()
    }

    fn run_style(&self, properties: Node<'_, '_>) -> TextStyle {
        let fill = child(properties, "solidFill");
        TextStyle {
            font_family: child(properties, "latin")
                .and_then(|l| l.attribute("typeface"))
                .filter(|f| !f.starts_with('+'))
                .map(str::to_string),
            font_size_pt: number(properties, "sz")
                .map(|s| s / 100.0)
                .filter(|s| (1.0..=409.0).contains(s)),
            bold: Some(is_true(properties, "b")),
            italic: Some(is_true(properties, "i")),
            underline: Some(properties.attribute("u").is_some_and(|u| u != "none")),
            strikethrough: Some(
                properties
                    .attribute("strike")
                    .is_some_and(|s| s != "noStrike"),
            ),
            foreground: fill.and_then(|f| self.theme.drawing_color(f)),
            background: None,
        }
    }
}

/// A markup-compatibility block offers one object in several forms; only one may be used.
///
/// The preferred form is taken first because the fallback of a newer chart or slicer is a text
/// box with a notice from Excel, which must not end up in the document as if it were content.
fn resolve_alternatives<'a, 'i>(node: Node<'a, 'i>) -> Vec<Node<'a, 'i>> {
    if node.tag_name().name() != "AlternateContent" {
        return vec![node];
    }
    ["Choice", "Fallback"]
        .into_iter()
        .filter_map(|name| child(node, name))
        .map(|branch| elements(branch).collect::<Vec<_>>())
        .find(|objects| !objects.is_empty())
        .unwrap_or_default()
}

#[derive(Default)]
struct CellPoint {
    row: u32,
    col: u32,
    inset_pt: f64,
    x: f64,
    y: f64,
}

impl CellPoint {
    fn read(node: Node<'_, '_>, sheet: &Sheet) -> Self {
        let value = |name: &str| {
            child(node, name)
                .and_then(|n| n.text())
                .and_then(|t| t.trim().parse::<f64>().ok())
                .filter(|v| v.is_finite())
                .unwrap_or(0.0)
                .max(0.0)
        };
        let row = (value("row") as u32).min(MAX_ROWS - 1);
        let col = (value("col") as u32).min(MAX_COLUMNS - 1);
        // Excel never lets an offset leave its cell, even if the file claims more.
        let inside =
            |axis: &Axis, index: u32, emu: f64| (emu / EMU_PER_POINT).min(axis.size(index));
        let inset_pt = inside(&sheet.columns, col, value("colOff"));
        Self {
            row,
            col,
            inset_pt,
            x: sheet.columns.offset(col) + inset_pt,
            y: sheet.rows.offset(row) + inside(&sheet.rows, row, value("rowOff")),
        }
    }
}

fn size_of(node: Node<'_, '_>) -> Option<(f64, f64)> {
    let side = |name: &str| integer(node, name).map(|v| f64::from(v) / EMU_PER_POINT);
    Some((side("cx")?, side("cy")?))
}

fn is_drawable(size: &(f64, f64)) -> bool {
    size.0 >= 1.0 && size.1 >= 1.0
}

/// Text of the comments part as `(cell, text)` pairs, for sheets that print their comments.
pub(super) fn read_comments(package: &Package<'_>, part: &str) -> Result<Vec<(String, String)>> {
    let Some(text) = package.text(part)? else {
        return Ok(Vec::new());
    };
    let xml = package.parse(text, part)?;
    let list = child(xml.root_element(), "commentList");
    Ok(list
        .into_iter()
        .flat_map(elements)
        .map(|comment| {
            let text = child(comment, "text")
                .into_iter()
                .flat_map(|t| t.descendants())
                .filter(|n| n.tag_name().name() == "t")
                .map(collect_text)
                .collect();
            let cell = attribute(comment, "ref").unwrap_or_default().to_string();
            (cell, text)
        })
        .collect())
}
