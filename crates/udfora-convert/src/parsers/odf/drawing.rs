//! Pictures, text boxes, shapes, embedded objects and form fields.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use udfora_core::CoreError;
use udfora_document::{
    Block, CellBorders, ColumnWidth, ImageAnchor, ImageElement, Inline, Paragraph, Table,
    TableCell, TableRow, TextRun, UnsupportedElement,
};

use super::images::{ImageSource, ImageTransform, LoadedImage, classify_href};
use super::pages::is_blank;
use super::styles::{Family, Resolved};
use super::text::Line;
use super::xml::{
    DRAW, FORM, Ns, OFFICE, STYLE, SVG, TEXT, XLINK, XNode, attr, attr_is, attr_pt, child,
    elements, kind, parse_part, part_text, percent, raw_text,
};
use super::{Ctx, Parser, Place, notes};
use crate::error::Result;

impl<'a> Parser<'a> {
    /// A drawing that stands between paragraphs.
    pub(super) fn block_drawing(
        &mut self,
        node: XNode<'a>,
        ctx: &Ctx,
        out: &mut Vec<Block>,
    ) -> Result<()> {
        let mut line = Line::new(Default::default());
        self.drawing(node, ctx, &mut line)?;
        if !line.inlines.is_empty() {
            out.push(Block::Paragraph(Paragraph {
                inlines: line.inlines,
                ..Paragraph::from_text("")
            }));
        }
        out.append(&mut line.after);
        Ok(())
    }

    pub(super) fn drawing(&mut self, node: XNode<'a>, ctx: &Ctx, line: &mut Line) -> Result<()> {
        match kind(node) {
            (Ns::Draw, "frame") => self.frame(node, ctx, line),
            (Ns::Draw, "a") => {
                self.note(&notes::IMAGE_LINK_DROPPED);
                self.nested_drawings(node, ctx, line)
            }
            (Ns::Draw, "g") => self.nested_drawings(node, ctx, line),
            (Ns::Draw, "control") => {
                self.form_control(node, line);
                Ok(())
            }
            _ => self.shape(node, ctx, line),
        }
    }

    fn nested_drawings(&mut self, node: XNode<'a>, ctx: &Ctx, line: &mut Line) -> Result<()> {
        for child in elements(node) {
            if matches!(kind(child), (Ns::Draw | Ns::Dr3d, name) if name != "glue-point") {
                self.drawing(child, ctx, line)?;
            }
        }
        Ok(())
    }

    fn box_context(ctx: &Ctx) -> Ctx {
        Ctx {
            place: if ctx.place == Place::Body {
                Place::TextBox
            } else {
                ctx.place
            },
            cell: None,
            ..ctx.clone()
        }
    }

    /// Vector shapes cannot be drawn, but text inside them is ordinary content.
    fn shape(&mut self, node: XNode<'a>, ctx: &Ctx, line: &mut Line) -> Result<()> {
        let inner = Self::box_context(ctx);
        let mut blocks = Vec::new();
        for content in elements(node) {
            if matches!(kind(content), (Ns::Text, "p" | "h" | "list")) {
                self.block(content, &inner, &mut blocks)?;
            }
        }
        if !is_blank(&blocks) {
            self.note(&notes::SHAPE_TEXT_KEPT);
            line.after.append(&mut blocks);
            return Ok(());
        }
        let is_line = matches!(kind(node), (Ns::Draw, "line" | "connector"));
        self.note(if is_line {
            &notes::LINE_DROPPED
        } else {
            &notes::DRAWING_LOST
        });
        line.inlines.push(unsupported(node, "vector drawing", None));
        Ok(())
    }

    fn frame(&mut self, node: XNode<'a>, ctx: &Ctx, line: &mut Line) -> Result<()> {
        let style = self
            .styles
            .resolve(ctx.scope, Family::Graphic, attr(node, DRAW, "style-name"));
        if let Some(text_box) = child(node, DRAW, "text-box") {
            return self.text_box(node, text_box, ctx, &style, line);
        }

        let has_object = elements(node).any(|n| {
            matches!(
                kind(n),
                (
                    Ns::Draw,
                    "object" | "object-ole" | "plugin" | "applet" | "floating-frame"
                )
            )
        });
        let transform = ImageTransform {
            crop_pt: style.graphic.crop_pt,
            quarter_turns: self.quarter_turns(node),
            flip_horizontal: style.graphic.flip_horizontal,
            flip_vertical: style.graphic.flip_vertical,
        };
        // Alternatives of the same picture follow each other; the first readable one wins.
        let mut external = false;
        let mut candidates = 0usize;
        for picture in elements(node).filter(|n| kind(*n) == (Ns::Draw, "image")) {
            candidates += 1;
            if let Some(image) = self.picture(picture, transform, &mut external)? {
                if has_object {
                    self.note(&notes::OBJECT_AS_IMAGE);
                }
                if image.crop_ignored {
                    self.note(&notes::IMAGE_TRANSFORM_DROPPED);
                }
                line.inlines
                    .push(self.image_element(node, &style, transform, &image));
                return Ok(());
            }
        }

        if external {
            self.note(&notes::EXTERNAL_BLOCKED);
            self.note(&notes::IMAGE_MISSING);
        } else if has_object {
            if let Some(formula) = self.formula(node)? {
                self.note(&notes::FORMULA_AS_TEXT);
                self.spend_text(formula.len())?;
                line.inlines
                    .push(unsupported(node, "formula", Some(formula)));
                return Ok(());
            }
            self.note(&notes::OBJECT_LOST);
        } else if candidates > 0 {
            self.note(&notes::IMAGE_LOST);
        } else {
            self.note(&notes::UNSUPPORTED_ELEMENT_EMPTY);
        }
        line.inlines
            .push(unsupported(node, "unreadable picture or object", None));
        Ok(())
    }

    fn picture(
        &mut self,
        node: XNode<'a>,
        transform: ImageTransform,
        external: &mut bool,
    ) -> Result<Option<LoadedImage>> {
        if let Some(data) = child(node, OFFICE, "binary-data") {
            let encoded: String = raw_text(data)
                .chars()
                .filter(|c| !c.is_ascii_whitespace())
                .collect();
            if encoded.len() / 4 * 3 > self.limits.max_image_bytes {
                return Err(CoreError::SecurityLimitExceeded(
                    "an embedded picture is too large".to_string(),
                )
                .into());
            }
            let Ok(raw) = BASE64.decode(encoded) else {
                return Ok(None);
            };
            return self
                .images
                .load_bytes(&raw, transform, self.limits, &mut self.doc);
        }
        let Some(href) = attr(node, XLINK, "href").filter(|h| !h.trim().is_empty()) else {
            return Ok(None);
        };
        match classify_href(href)? {
            ImageSource::External => {
                *external = true;
                Ok(None)
            }
            ImageSource::Package(entry) => {
                self.images
                    .load_entry(self.archive, &entry, transform, self.limits, &mut self.doc)
            }
        }
    }

    fn image_element(
        &self,
        frame: XNode<'a>,
        style: &Resolved,
        transform: ImageTransform,
        image: &LoadedImage,
    ) -> Inline {
        let relative = |name: &str, whole: f64| {
            attr(frame, STYLE, name)
                .and_then(percent)
                .map(|p| p * whole)
        };
        let layout = &self.doc.page_layout;
        let mut width = attr_pt(frame, SVG, "width")
            .or_else(|| relative("rel-width", layout.printable_width_pt()))
            .filter(|v| *v > 0.0);
        let mut height = attr_pt(frame, SVG, "height")
            .or_else(|| relative("rel-height", layout.printable_height_pt()))
            .filter(|v| *v > 0.0);
        let turned = transform.quarter_turns % 2 == 1;
        if turned {
            // The frame states its size before rotation.
            std::mem::swap(&mut width, &mut height);
        }
        let (natural_w, natural_h) = if turned {
            (image.natural_height_pt, image.natural_width_pt)
        } else {
            (image.natural_width_pt, image.natural_height_pt)
        };
        let ratio = natural_h / natural_w;
        let (width_pt, height_pt) = match (width, height) {
            (Some(w), Some(h)) => (w, h),
            (Some(w), None) => (w, w * ratio),
            (None, Some(h)) => (h / ratio, h),
            (None, None) => (natural_w, natural_h),
        };
        let alt_text = ["title", "desc"]
            .iter()
            .filter_map(|name| child(frame, SVG, name))
            .map(|n| raw_text(n).trim().to_string())
            .find(|t| !t.is_empty());
        let anchor = if attr_is(frame, TEXT, "anchor-type", "as-char") {
            ImageAnchor::Inline
        } else {
            ImageAnchor::Floating {
                horizontal_pt: attr_pt(frame, SVG, "x").unwrap_or(0.0),
                vertical_pt: attr_pt(frame, SVG, "y").unwrap_or(0.0),
                wrap_mode: style
                    .graphic
                    .wrap
                    .clone()
                    .unwrap_or_else(|| "none".to_string()),
            }
        };
        Inline::Image(ImageElement {
            resource_id: image.resource_id.clone(),
            width_pt: width_pt.max(1.0),
            height_pt: height_pt.max(1.0),
            anchor,
            alt_text,
        })
    }

    /// Clockwise quarter turns of `draw:transform`; other angles are reported and ignored.
    fn quarter_turns(&mut self, frame: XNode<'a>) -> u8 {
        let Some(radians) = attr(frame, DRAW, "transform").and_then(rotation) else {
            return 0;
        };
        // ODF angles run counter-clockwise.
        let turns = -radians / std::f64::consts::FRAC_PI_2;
        let nearest = turns.round();
        if (turns - nearest).abs() > 0.02 {
            self.note(&notes::IMAGE_TRANSFORM_DROPPED);
            return 0;
        }
        nearest.rem_euclid(4.0) as u8
    }

    fn text_box(
        &mut self,
        frame: XNode<'a>,
        text_box: XNode<'a>,
        ctx: &Ctx,
        style: &Resolved,
        line: &mut Line,
    ) -> Result<()> {
        let bordered = style.borders.any_visible();
        let mut inner = Self::box_context(ctx);
        if bordered {
            inner.table_depth += 1;
        }
        let mut blocks = Vec::new();
        self.container(text_box, &inner, &mut blocks)?;
        if is_blank(&blocks) && !bordered {
            return Ok(());
        }
        self.note(&notes::TEXT_BOX_FLATTENED);
        if !bordered {
            line.after.append(&mut blocks);
            return Ok(());
        }
        // A one-cell table keeps the frame around the text visible.
        let width = attr_pt(frame, SVG, "width").filter(|v| *v > 0.0);
        let mut cell = TableCell::new(0, 0, blocks);
        cell.borders = style.borders;
        cell.padding = style.padding;
        line.after.push(Block::Table(Table {
            name: None,
            column_count: 1,
            column_widths: vec![width.map_or(ColumnWidth::Auto, ColumnWidth::Points)],
            default_borders: CellBorders::none(),
            default_padding: Default::default(),
            rows: vec![TableRow {
                name: None,
                is_header: false,
                height_pt: None,
                cells: vec![cell],
            }],
        }));
        Ok(())
    }

    fn form_control(&mut self, node: XNode<'a>, line: &mut Line) {
        self.note(&notes::FORM_CONTROL_AS_TEXT);
        let text = attr(node, DRAW, "control")
            .and_then(|id| self.controls.get(id))
            .map(|control| control_text(*control))
            .unwrap_or_default();
        if text.is_empty() {
            line.inlines
                .push(unsupported(node, "empty form field", None));
        } else {
            line.inlines.push(Inline::TextRun(TextRun::plain(text)));
        }
    }

    /// Reads an embedded MathML formula as one line of text.
    fn formula(&mut self, frame: XNode<'a>) -> Result<Option<String>> {
        let Some(object) = child(frame, DRAW, "object") else {
            return Ok(None);
        };
        let entry = match attr(object, XLINK, "href").map(classify_href) {
            Some(href) => match href? {
                ImageSource::Package(folder) => {
                    format!("{}/content.xml", folder.trim_end_matches('/'))
                }
                ImageSource::External => {
                    self.note(&notes::EXTERNAL_BLOCKED);
                    return Ok(None);
                }
            },
            None => return Ok(None),
        };
        let Some(text) = part_text(self.archive, &entry, self.limits)? else {
            return Ok(None);
        };
        // Older formula files start with a DOCTYPE and cannot be read safely.
        let Ok(xml) = parse_part(text, &entry, self.limits) else {
            return Ok(None);
        };
        let root = xml.root_element();
        if root.tag_name().name() != "math" {
            return Ok(None);
        }
        let mut out = String::new();
        let complete = linear_formula(root, &mut out);
        Ok((complete && !out.trim().is_empty()).then(|| out.trim().to_string()))
    }
}

fn unsupported(node: XNode<'_>, reason: &str, fallback_text: Option<String>) -> Inline {
    Inline::Unsupported(UnsupportedElement {
        source_tag: node.tag_name().name().to_string(),
        reason: reason.to_string(),
        fallback_text,
    })
}

/// Extracts the angle from `rotate (1.5707) translate (1cm 2cm)`.
fn rotation(transform: &str) -> Option<f64> {
    let after = transform.split("rotate").nth(1)?;
    let inner = after.trim_start().strip_prefix('(')?;
    let angle = inner[..inner.find(')')?].trim().parse::<f64>().ok()?;
    (angle.is_finite() && angle.abs() > 0.001).then_some(angle)
}

/// What the user sees in a form field.
fn control_text(control: XNode<'_>) -> String {
    let label = attr(control, FORM, "label").unwrap_or_default().trim();
    match control.tag_name().name() {
        "checkbox" | "radio" => {
            let checked = attr_is(control, FORM, "current-state", "checked")
                || attr_is(control, FORM, "current-selected", "true")
                || (attr(control, FORM, "current-state").is_none()
                    && attr(control, FORM, "current-selected").is_none()
                    && (attr_is(control, FORM, "state", "checked")
                        || attr_is(control, FORM, "selected", "true")));
            format!("[{}] {label}", if checked { "X" } else { " " })
                .trim_end()
                .to_string()
        }
        "listbox" => {
            let selected: Vec<&str> = elements(control)
                .filter(|o| {
                    attr_is(*o, FORM, "current-selected", "true")
                        || attr_is(*o, FORM, "selected", "true")
                })
                .filter_map(|o| attr(o, FORM, "label"))
                .collect();
            selected.join(", ")
        }
        "password" | "hidden" => String::new(),
        _ => attr(control, FORM, "current-value")
            .or_else(|| attr(control, FORM, "value"))
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .unwrap_or(label)
            .to_string(),
    }
}

/// Writes MathML on one line, for example `(a+b)/(c)`. Returns `false` when the formula uses a
/// layout that one line cannot express, because a wrong formula is worse than a missing one.
fn linear_formula(node: XNode<'_>, out: &mut String) -> bool {
    let parts: Vec<XNode<'_>> = elements(node).collect();
    let group = |part: Option<&XNode<'_>>, out: &mut String| -> bool {
        let Some(part) = part else {
            return false;
        };
        let mut inner = String::new();
        let complete = linear_formula(*part, &mut inner);
        let inner = inner.trim();
        if inner.chars().count() <= 1 || inner.chars().all(|c| c.is_ascii_digit()) {
            out.push_str(inner);
        } else {
            out.push('(');
            out.push_str(inner);
            out.push(')');
        }
        complete
    };
    match node.tag_name().name() {
        "mi" | "mn" | "mo" | "mtext" | "ms" => {
            out.push_str(raw_text(node).trim());
            true
        }
        "math" | "mrow" | "mstyle" | "semantics" | "mpadded" => parts
            .iter()
            .filter(|p| !matches!(p.tag_name().name(), "annotation" | "annotation-xml"))
            .all(|p| linear_formula(*p, out)),
        "mspace" => {
            out.push(' ');
            true
        }
        "mfrac" => {
            let top = group(parts.first(), out);
            out.push('/');
            top && group(parts.get(1), out)
        }
        "msup" => {
            let base = group(parts.first(), out);
            out.push('^');
            base && group(parts.get(1), out)
        }
        "msub" => {
            let base = group(parts.first(), out);
            out.push('_');
            base && group(parts.get(1), out)
        }
        "msqrt" => {
            out.push_str("√(");
            let complete = parts.iter().all(|p| linear_formula(*p, out));
            out.push(')');
            complete
        }
        "mfenced" => {
            out.push('(');
            let complete = parts.iter().enumerate().all(|(i, p)| {
                if i > 0 {
                    out.push_str(", ");
                }
                linear_formula(*p, out)
            });
            out.push(')');
            complete
        }
        _ => false,
    }
}
