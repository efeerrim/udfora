use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD as BASE64_STD, STANDARD_NO_PAD as BASE64_NO_PAD};
use roxmltree::{Document as XmlDoc, Node, ParsingOptions};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use udfora_core::io_safe::read_file_bounded;
use udfora_core::{
    CoreError, Diagnostic, DiagnosticCategory, DiagnosticCollector, DiagnosticSeverity,
    SafeZipArchive, SecurityLimits, SourceFormat, ZipEntryPolicy, sanitize_text_for_log,
};
use udfora_document::{
    Block, BorderEdge, BorderStyle, CellBorders, Color, ColumnWidth, Document, DocumentStats,
    FieldElement, HeaderFooterKind, HeaderFooterSection, Hyperlink, ImageAnchor, ImageElement,
    ImageResource, Inline, LineSpacing, ListItem, ListKind, PageLayout, PageMargins,
    PageOrientation, Paragraph, ParagraphStyle, SignatureInfo, StyleDefinition, TabAlignment,
    TabLeader, TabStop, Table, TableCell, TableRow, TextAlignment, TextRun, TextStyle,
    UnsupportedElement, VerticalAlign,
};

use crate::encoding::decode_xml_bytes;
use crate::error::{Result, UdfError};
use crate::utf16::Utf16OffsetMap;
use crate::writer::uyap_link_url;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchiveEntrySummary {
    pub name: String,
    pub compressed_bytes: u64,
    pub uncompressed_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UdfInspection {
    pub format_id: Option<String>,
    pub xml_encoding: String,
    pub entries: Vec<ArchiveEntrySummary>,
    pub has_content_xml: bool,
    pub has_document_properties: bool,
    pub signature: SignatureInfo,
    pub text_pool_chars: usize,
    pub text_pool_utf16_units: usize,
    pub stats: DocumentStats,
    pub page_layout: PageLayout,
    pub document_properties: BTreeMap<String, String>,
    pub diagnostics: Vec<Diagnostic>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_xml: Option<String>,
}

#[derive(Debug, Clone)]
pub struct UdfReadOutput {
    pub document: Document,
    pub inspection: UdfInspection,
    pub raw_content_xml: String,
}

pub fn read_udf_file(path: &Path, limits: &SecurityLimits) -> Result<UdfReadOutput> {
    let bytes = read_file_bounded(path, limits.max_compressed_bytes)?;
    read_udf_bytes(&bytes, limits)
}

pub fn inspect_udf_file(
    path: &Path,
    limits: &SecurityLimits,
    include_xml: bool,
) -> Result<UdfInspection> {
    let mut out = read_udf_file(path, limits)?;
    if include_xml {
        out.inspection.content_xml = Some(out.raw_content_xml);
    }
    Ok(out.inspection)
}

pub fn inspect_udf_bytes(
    bytes: &[u8],
    limits: &SecurityLimits,
    include_xml: bool,
) -> Result<UdfInspection> {
    let mut out = read_udf_bytes(bytes, limits)?;
    if include_xml {
        out.inspection.content_xml = Some(out.raw_content_xml);
    }
    Ok(out.inspection)
}

pub fn read_udf_bytes(bytes: &[u8], limits: &SecurityLimits) -> Result<UdfReadOutput> {
    let archive = SafeZipArchive::from_bytes(bytes, limits, ZipEntryPolicy::RootOnly)?;
    let mut diagnostics = DiagnosticCollector::new(limits.max_diagnostics);

    let mut entry_summaries = Vec::with_capacity(archive.len());
    let mut signature = SignatureInfo::default();
    let mut has_document_properties = false;

    for name in archive.entry_names() {
        if let Some(entry) = archive.get(name) {
            entry_summaries.push(ArchiveEntrySummary {
                name: entry.name.clone(),
                compressed_bytes: entry.compressed_size,
                uncompressed_bytes: entry.bytes.len() as u64,
            });
            match name.as_str() {
                "content.xml" => {}
                "documentproperties.xml" => has_document_properties = true,
                "sign.sgn" => {
                    signature = SignatureInfo {
                        present: true,
                        size_bytes: entry.bytes.len() as u64,
                    };
                }
                other => {
                    diagnostics.push(Diagnostic::new(
                        "udf.unexpected_archive_entry",
                        DiagnosticSeverity::Warning,
                        DiagnosticCategory::Structure,
                        format!("archive.{other}"),
                        format!("Unexpected entry '{other}' present in UDF archive."),
                        format!("UDF arşivinde beklenmeyen '{other}' girdisi bulundu."),
                    ));
                }
            }
        }
    }

    let content_raw = archive
        .get_bytes("content.xml")
        .ok_or(UdfError::MissingContentXml)?;
    if content_raw.len() > limits.max_xml_bytes {
        return Err(CoreError::SecurityLimitExceeded(format!(
            "content.xml size {} exceeds limit {}",
            content_raw.len(),
            limits.max_xml_bytes
        ))
        .into());
    }

    let decoded = decode_xml_bytes(content_raw)?;
    if decoded.had_replacement_chars {
        diagnostics.push(Diagnostic::new(
            "udf.encoding_replacement",
            DiagnosticSeverity::Error,
            DiagnosticCategory::Fidelity,
            "content.xml",
            "Character decoding produced Unicode replacement characters.",
            "Karakter çözme sırasında Unicode ikame karakterleri oluştu.",
        ));
    }

    let xml = parse_xml_strict(&decoded.text, "content.xml", limits)?;
    let root = xml.root_element();
    if root.tag_name().name() != "template" {
        return Err(UdfError::UnsupportedStructure(format!(
            "expected root element <template>, found <{}>",
            root.tag_name().name()
        )));
    }

    let format_id = root.attribute("format_id").map(ToString::to_string);
    if let Some(fid) = &format_id {
        if fid != "1.8" && fid != "1.7" {
            diagnostics.push(Diagnostic::new(
                "udf.unrecognized_format_id",
                DiagnosticSeverity::Warning,
                DiagnosticCategory::Compatibility,
                "template.format_id",
                format!("Unrecognized UDF format_id '{fid}'; expected '1.8' or '1.7'."),
                format!("Tanınmayan UDF format_id '{fid}'; beklenen '1.8' veya '1.7'."),
            ));
        }
    } else {
        diagnostics.push(Diagnostic::new(
            "udf.missing_format_id",
            DiagnosticSeverity::Warning,
            DiagnosticCategory::Structure,
            "template",
            "Root <template> element is missing format_id attribute.",
            "Kök <template> öğesinde format_id özniteliği eksik.",
        ));
    }

    let content_node = root
        .children()
        .find(|n| n.is_element() && n.tag_name().name() == "content")
        .ok_or_else(|| UdfError::InvalidXml {
            entry: "content.xml".to_string(),
            message: "missing top-level <content> text pool".to_string(),
        })?;
    let pool_text = collect_node_text(content_node);
    let utf16_map = Utf16OffsetMap::new(&pool_text);

    let mut builder = UdfModelBuilder {
        pool: &pool_text,
        utf16_map: &utf16_map,
        styles: HashMap::new(),
        doc: Document::default(),
        limits,
        diagnostics: &mut diagnostics,
        total_image_bytes: 0,
        extracted_text_bytes: 0,
        max_extracted_text_bytes: limits.max_xml_bytes.saturating_mul(2),
    };
    builder.doc.metadata.source_format = Some(SourceFormat::Udf);
    builder.doc.metadata.signature = signature.clone();

    if let Some(props) = child_element(root, "properties") {
        if let Some(pf) = child_element(props, "pageFormat") {
            builder.parse_page_format(pf);
        } else {
            builder.diagnostics.push(Diagnostic::new(
                "udf.missing_page_format",
                DiagnosticSeverity::Warning,
                DiagnosticCategory::Structure,
                "properties",
                "<properties> is missing <pageFormat>; using A4 defaults.",
                "<properties> içinde <pageFormat> eksik; A4 varsayılanları kullanılıyor.",
            ));
        }
    }

    if let Some(styles_node) = child_element(root, "styles") {
        for style_el in styles_node
            .children()
            .filter(|n| n.is_element() && n.tag_name().name() == "style")
        {
            let def = parse_style_definition(style_el);
            if !def.name.is_empty() {
                builder.styles.insert(def.name.clone(), def.clone());
                builder.doc.styles.push(def);
            }
        }
    }

    let elements_node = child_element(root, "elements").ok_or_else(|| UdfError::InvalidXml {
        entry: "content.xml".to_string(),
        message: "missing <elements> container".to_string(),
    })?;
    let default_resolver = elements_node.attribute("resolver").map(ToString::to_string);

    for (idx, child) in elements_node
        .children()
        .filter(|n| n.is_element())
        .enumerate()
    {
        match child.tag_name().name() {
            "header" => {
                let start_page = child
                    .attribute("startPage")
                    .and_then(|v| v.parse::<u32>().ok())
                    .unwrap_or(1);
                let mut blocks = builder.parse_blocks(
                    child,
                    &format!("elements.header[{idx}]"),
                    default_resolver.as_deref(),
                    0,
                )?;
                push_page_number(child, &mut blocks);
                builder.doc.headers.push(HeaderFooterSection {
                    kind: HeaderFooterKind::Header,
                    start_page,
                    blocks,
                });
            }
            "footer" => {
                let start_page = child
                    .attribute("startPage")
                    .and_then(|v| v.parse::<u32>().ok())
                    .unwrap_or(1);
                let mut blocks = builder.parse_blocks(
                    child,
                    &format!("elements.footer[{idx}]"),
                    default_resolver.as_deref(),
                    0,
                )?;
                push_page_number(child, &mut blocks);
                builder.doc.footers.push(HeaderFooterSection {
                    kind: HeaderFooterKind::Footer,
                    start_page,
                    blocks,
                });
            }
            _ => {
                let block = builder.parse_block(
                    child,
                    &format!("elements.body[{idx}]"),
                    default_resolver.as_deref(),
                    0,
                )?;
                builder.doc.body.push(block);
            }
        }
    }

    let mut document = builder.doc;

    if let Some(props_raw) = archive.get_bytes("documentproperties.xml") {
        if props_raw.len() > limits.max_xml_bytes {
            return Err(CoreError::SecurityLimitExceeded(format!(
                "documentproperties.xml size {} exceeds limit {}",
                props_raw.len(),
                limits.max_xml_bytes
            ))
            .into());
        }
        let props_decoded = decode_xml_bytes(props_raw)?;
        let props_xml = parse_xml_strict(&props_decoded.text, "documentproperties.xml", limits)?;
        parse_document_properties(props_xml.root_element(), &mut document);
    }

    let stats = document.stats();
    let inspection = UdfInspection {
        format_id,
        xml_encoding: decoded.encoding_name,
        entries: entry_summaries,
        has_content_xml: true,
        has_document_properties,
        signature,
        text_pool_chars: pool_text.chars().count(),
        text_pool_utf16_units: utf16_map.total_utf16_units(),
        stats,
        page_layout: document.page_layout.clone(),
        document_properties: document.metadata.custom_properties.clone(),
        diagnostics: diagnostics.into_vec(),
        content_xml: None,
    };

    Ok(UdfReadOutput {
        document,
        inspection,
        raw_content_xml: decoded.text,
    })
}

pub(crate) fn parse_xml_strict<'a>(
    xml_text: &'a str,
    entry: &str,
    limits: &SecurityLimits,
) -> Result<XmlDoc<'a>> {
    // Reject any DTD/entity declaration explicitly (XXE protection).
    let opts = ParsingOptions {
        allow_dtd: false,
        nodes_limit: limits.max_xml_nodes as u32,
        ..Default::default()
    };
    let doc = XmlDoc::parse_with_options(xml_text, opts).map_err(|e| match e {
        roxmltree::Error::NodesLimitReached => UdfError::from(CoreError::SecurityLimitExceeded(
            format!("{entry} has more than {} XML nodes", limits.max_xml_nodes),
        )),
        other => UdfError::InvalidXml {
            entry: entry.to_string(),
            message: other.to_string(),
        },
    })?;

    // Enforce maximum element nesting depth.
    check_xml_depth(doc.root(), 0, limits.max_xml_depth)?;
    Ok(doc)
}

fn check_xml_depth(node: Node<'_, '_>, depth: usize, max_depth: usize) -> Result<()> {
    if depth > max_depth {
        return Err(CoreError::SecurityLimitExceeded(format!(
            "XML nesting depth exceeded limit ({max_depth})"
        ))
        .into());
    }
    for child in node.children() {
        if child.is_element() {
            check_xml_depth(child, depth + 1, max_depth)?;
        }
    }
    Ok(())
}

fn child_element<'a, 'input>(node: Node<'a, 'input>, tag: &str) -> Option<Node<'a, 'input>> {
    node.children()
        .find(|n| n.is_element() && n.tag_name().name() == tag)
}

fn collect_node_text(node: Node<'_, '_>) -> String {
    let mut out = String::new();
    for child in node.children() {
        if let Some(t) = child.text() {
            out.push_str(t);
        }
    }
    out
}

struct UdfModelBuilder<'a> {
    pool: &'a str,
    utf16_map: &'a Utf16OffsetMap,
    styles: HashMap<String, StyleDefinition>,
    doc: Document,
    limits: &'a SecurityLimits,
    diagnostics: &'a mut DiagnosticCollector,
    total_image_bytes: usize,
    extracted_text_bytes: usize,
    max_extracted_text_bytes: usize,
}

impl<'a> UdfModelBuilder<'a> {
    fn parse_page_format(&mut self, node: Node<'_, '_>) {
        let mut layout = PageLayout::default();
        if let Some(ms) = node.attribute("mediaSizeName") {
            layout.media_size_name = ms.to_string();
            match ms {
                "1" => {
                    layout.width_pt = 595.28;
                    layout.height_pt = 841.89;
                }
                "2" => {
                    layout.width_pt = 419.53;
                    layout.height_pt = 595.28;
                }
                "3" => {
                    layout.width_pt = 612.0;
                    layout.height_pt = 792.0;
                }
                "4" => {
                    layout.width_pt = 515.91;
                    layout.height_pt = 728.50;
                }
                "5" => {
                    layout.width_pt = 612.0;
                    layout.height_pt = 1008.0;
                }
                _ => {
                    self.diagnostics.push(Diagnostic::new(
                        "udf.unknown_media_size",
                        DiagnosticSeverity::Warning,
                        DiagnosticCategory::Compatibility,
                        "properties.pageFormat",
                        format!(
                            "Unrecognized mediaSizeName '{ms}'; falling back to A4 dimensions."
                        ),
                        format!("Tanınmayan mediaSizeName '{ms}'; A4 boyutları varsayıldı."),
                    ));
                }
            }
        }

        match node.attribute("paperOrientation") {
            Some("0") => {
                layout.orientation = PageOrientation::Landscape;
                std::mem::swap(&mut layout.width_pt, &mut layout.height_pt);
            }
            Some("1") | None => {
                layout.orientation = PageOrientation::Portrait;
            }
            Some(other) => {
                self.diagnostics.push(Diagnostic::new(
                    "udf.unknown_orientation",
                    DiagnosticSeverity::Warning,
                    DiagnosticCategory::Compatibility,
                    "properties.pageFormat",
                    format!("Unrecognized paperOrientation '{other}'; defaulting to portrait."),
                    format!("Tanınmayan paperOrientation '{other}'; dikey yönelim varsayıldı."),
                ));
            }
        }

        layout.margins = PageMargins {
            left_pt: attr_f64(node, "leftMargin").unwrap_or(layout.margins.left_pt),
            right_pt: attr_f64(node, "rightMargin").unwrap_or(layout.margins.right_pt),
            top_pt: attr_f64(node, "topMargin").unwrap_or(layout.margins.top_pt),
            bottom_pt: attr_f64(node, "bottomMargin").unwrap_or(layout.margins.bottom_pt),
        };
        layout.header_offset_pt =
            attr_f64(node, "headerFOffset").unwrap_or(layout.header_offset_pt);
        layout.footer_offset_pt =
            attr_f64(node, "footerFOffset").unwrap_or(layout.footer_offset_pt);

        self.doc.page_layout = layout;
    }

    fn parse_blocks(
        &mut self,
        container: Node<'_, '_>,
        loc: &str,
        default_resolver: Option<&str>,
        table_depth: usize,
    ) -> Result<Vec<Block>> {
        let mut out = Vec::new();
        for (idx, child) in container.children().filter(|n| n.is_element()).enumerate() {
            out.push(self.parse_block(
                child,
                &format!("{loc}[{idx}]"),
                default_resolver,
                table_depth,
            )?);
        }
        Ok(out)
    }

    fn parse_block(
        &mut self,
        node: Node<'_, '_>,
        loc: &str,
        default_resolver: Option<&str>,
        table_depth: usize,
    ) -> Result<Block> {
        match node.tag_name().name() {
            "paragraph" => Ok(Block::Paragraph(self.parse_paragraph(
                node,
                loc,
                default_resolver,
            )?)),
            "table" => Ok(Block::Table(self.parse_table(
                node,
                loc,
                default_resolver,
                table_depth,
            )?)),
            "page-break" => {
                // Validate any wrapped <paragraph> span inside UYAP native <page-break> elements.
                for child in node.children().filter(|n| n.is_element()) {
                    let _ = self.parse_block(child, loc, default_resolver, table_depth)?;
                }
                Ok(Block::PageBreak)
            }
            other => {
                let safe_tag = sanitize_text_for_log(other, 64);
                self.diagnostics.push(Diagnostic::new(
                    "udf.unknown_block_element",
                    DiagnosticSeverity::Warning,
                    DiagnosticCategory::Structure,
                    loc.to_string(),
                    format!("Preserved unrecognized UDF block element <{safe_tag}>."),
                    format!("Tanınmayan UDF blok öğesi <{safe_tag}> korundu."),
                ));
                let fallback_text = self.try_read_span(node).ok().flatten();
                Ok(Block::Unsupported(UnsupportedElement {
                    source_tag: safe_tag,
                    reason: "Unrecognized UDF block element".to_string(),
                    fallback_text,
                }))
            }
        }
    }

    fn parse_paragraph(
        &mut self,
        node: Node<'_, '_>,
        loc: &str,
        default_resolver: Option<&str>,
    ) -> Result<Paragraph> {
        let style_name = node
            .attribute("resolver")
            .or(default_resolver)
            .map(ToString::to_string);
        let base_style = style_name
            .as_deref()
            .and_then(|name| self.styles.get(name))
            .cloned();

        let para_style = match &base_style {
            Some(s) => s.paragraph.merge_over(&parse_paragraph_style(node)),
            None => parse_paragraph_style(node),
        };
        let para_text_style = match &base_style {
            Some(s) => s.text.merge_over(&parse_text_style(node)),
            None => parse_text_style(node),
        };

        let mut inlines = Vec::new();
        let mut last_run_idx: Option<usize> = None;

        for (idx, child) in node.children().filter(|n| n.is_element()).enumerate() {
            let child_loc = format!("{loc}.inlines[{idx}]");
            let tag = child.tag_name().name();

            let mut run_base = para_text_style.clone();
            if let Some(res) = child.attribute("resolver")
                && let Some(resolved) = self.styles.get(res)
            {
                run_base = run_base.merge_over(&resolved.text);
            }
            let effective_style = run_base.merge_over(&parse_text_style(child));

            match tag {
                "content" | "space" => {
                    if let Some(text) = self.read_required_span(child)? {
                        let run = TextRun {
                            text,
                            style: effective_style,
                        };
                        match child.attribute("urlLinkData").filter(|url| !url.is_empty()) {
                            Some(url) if uyap_link_url(url).is_some() => {
                                push_link_run(&mut inlines, url, run);
                            }
                            other => {
                                if other.is_some() {
                                    self.diagnostics.push(Diagnostic::new(
                                        "udf.unsafe_link_ignored",
                                        DiagnosticSeverity::Warning,
                                        DiagnosticCategory::Security,
                                        child_loc,
                                        "A link that does not point to a web or e-mail address was ignored; its text was kept.",
                                        "Web veya e-posta adresine gitmeyen bir bağlantı yok sayıldı; metni korundu.",
                                    ));
                                }
                                inlines.push(Inline::TextRun(run));
                            }
                        }
                        last_run_idx = Some(inlines.len() - 1);
                    }
                }
                "tab" => {
                    // Validate span offsets if present.
                    let _ = self.try_read_span(child)?;
                    inlines.push(Inline::Tab);
                    last_run_idx = None;
                }
                "field" => {
                    let display_text = self.try_read_span(child)?.unwrap_or_default();
                    inlines.push(Inline::Field(FieldElement {
                        name: child.attribute("fieldName").unwrap_or_default().to_string(),
                        field_type: child.attribute("fieldType").map(ToString::to_string),
                        group_name: child.attribute("fieldGroupName").map(ToString::to_string),
                        display_text,
                        style: effective_style,
                    }));
                    last_run_idx = Some(inlines.len() - 1);
                }
                "image" => {
                    // Validate span offset if present (UYAP uses length="1" pointing to \uFFFC).
                    if let Some(placeholder) = self.try_read_span(child)?
                        && placeholder != "\u{FFFC}"
                    {
                        self.diagnostics.push(Diagnostic::new(
                            "udf.image_placeholder_mismatch",
                            DiagnosticSeverity::Warning,
                            DiagnosticCategory::Structure,
                            child_loc.clone(),
                            "Embedded <image> offset span did not reference the U+FFFC object replacement marker.",
                            "Gömülü <image> ofset aralığı U+FFFC nesne yer tutucusunu işaret etmiyor.",
                        ));
                    }
                    let width_pt = attr_f64(child, "width").unwrap_or(0.0);
                    let height_pt = attr_f64(child, "height").unwrap_or(0.0);
                    if let Some(encoded) = child.attribute("imageData") {
                        if let Some((resource_id, px_w, px_h)) =
                            self.decode_image_resource(encoded, &child_loc)
                        {
                            let w = if width_pt > 0.0 {
                                width_pt
                            } else {
                                (px_w as f64) * 0.75
                            };
                            let h = if height_pt > 0.0 {
                                height_pt
                            } else {
                                (px_h as f64) * 0.75
                            };
                            inlines.push(Inline::Image(ImageElement {
                                resource_id,
                                width_pt: w.max(1.0),
                                height_pt: h.max(1.0),
                                anchor: ImageAnchor::Inline,
                                alt_text: None,
                            }));
                            last_run_idx = None;
                        }
                    } else {
                        self.diagnostics.push(Diagnostic::new(
                            "udf.image_missing_data",
                            DiagnosticSeverity::Error,
                            DiagnosticCategory::Structure,
                            child_loc,
                            "Embedded <image> element is missing imageData attribute.",
                            "Gömülü <image> öğesinde imageData özniteliği eksik.",
                        ));
                    }
                }
                "page-break" => {
                    inlines.push(Inline::LineBreak);
                    last_run_idx = None;
                }
                other => {
                    self.diagnostics.push(Diagnostic::new(
                        "udf.unknown_inline_element",
                        DiagnosticSeverity::Warning,
                        DiagnosticCategory::Structure,
                        child_loc,
                        format!("Preserved unrecognized UDF inline element <{other}>."),
                        format!("Tanınmayan UDF satır içi öğesi <{other}> korundu."),
                    ));
                    let fallback_text = self.try_read_span(child).ok().flatten();
                    inlines.push(Inline::Unsupported(UnsupportedElement {
                        source_tag: other.to_string(),
                        reason: "Unrecognized UDF inline element".to_string(),
                        fallback_text,
                    }));
                }
            }
        }

        // Remove the single structural paragraph-terminating LF from the final span.
        if let Some(idx) = last_run_idx {
            match &mut inlines[idx] {
                Inline::TextRun(run) if run.text.ends_with('\n') => {
                    run.text.pop();
                    if run.text.is_empty() {
                        inlines.remove(idx);
                    }
                }
                Inline::Field(field) if field.display_text.ends_with('\n') => {
                    field.display_text.pop();
                }
                Inline::Hyperlink(link) => {
                    if let Some(run) = link.runs.last_mut()
                        && run.text.ends_with('\n')
                    {
                        run.text.pop();
                    }
                }
                _ => {}
            }
        }

        Ok(Paragraph {
            style_name,
            style: para_style,
            default_text_style: para_text_style,
            inlines,
        })
    }

    fn parse_table(
        &mut self,
        node: Node<'_, '_>,
        loc: &str,
        default_resolver: Option<&str>,
        table_depth: usize,
    ) -> Result<Table> {
        if table_depth > 16 {
            return Err(CoreError::SecurityLimitExceeded(
                "nested table depth exceeded safety bound (16)".to_string(),
            )
            .into());
        }

        let name = node.attribute("tableName").map(ToString::to_string);
        let declared_cols = node
            .attribute("columnCount")
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0);
        if declared_cols > self.limits.max_table_columns {
            return Err(CoreError::SecurityLimitExceeded(format!(
                "table columnCount {declared_cols} exceeds limit {}",
                self.limits.max_table_columns
            ))
            .into());
        }
        let mut column_widths = Vec::new();
        if let Some(spans) = node.attribute("columnSpans") {
            for part in spans.split(',') {
                if let Ok(v) = part.trim().parse::<f64>()
                    && v.is_finite()
                    && v >= 0.0
                {
                    column_widths.push(ColumnWidth::Points(v));
                }
            }
        }

        let table_borders = parse_udf_borders(node);
        let mut rows = Vec::new();
        let mut occupied: HashSet<(usize, usize)> = HashSet::new();
        let mut max_col = declared_cols;
        let mut total_cells = 0usize;

        for (ri, rn) in node
            .children()
            .filter(|n| n.is_element() && n.tag_name().name() == "row")
            .enumerate()
        {
            let mut row = TableRow {
                name: rn.attribute("rowName").map(ToString::to_string),
                is_header: rn.attribute("rowType").is_some_and(|t| t == "headerRow"),
                height_pt: attr_f64(rn, "height").filter(|&h| h > 0.0),
                cells: Vec::new(),
            };

            let mut col = 0usize;
            for (ci, cn) in rn
                .children()
                .filter(|n| n.is_element() && n.tag_name().name() == "cell")
                .enumerate()
            {
                while occupied.contains(&(ri, col)) {
                    col += 1;
                }
                let row_span = cn
                    .attribute("rowspan")
                    .or_else(|| cn.attribute("rowSpan"))
                    .and_then(|v| v.parse::<usize>().ok())
                    .filter(|&v| v >= 1)
                    .unwrap_or(1);
                let col_span = cn
                    .attribute("colspan")
                    .or_else(|| cn.attribute("colSpan"))
                    .and_then(|v| v.parse::<usize>().ok())
                    .filter(|&v| v >= 1)
                    .unwrap_or(1);

                if row_span > self.limits.max_table_cells
                    || col_span > self.limits.max_table_columns
                {
                    return Err(CoreError::SecurityLimitExceeded(
                        "table cell span exceeds safety limit".to_string(),
                    )
                    .into());
                }
                let row_end = ri.checked_add(row_span).ok_or_else(|| {
                    CoreError::SecurityLimitExceeded("table row_span overflow".to_string())
                })?;
                let col_end = col.checked_add(col_span).ok_or_else(|| {
                    CoreError::SecurityLimitExceeded("table col_span overflow".to_string())
                })?;

                for r in ri..row_end {
                    for c in col..col_end {
                        total_cells += 1;
                        if total_cells > self.limits.max_table_cells {
                            return Err(CoreError::SecurityLimitExceeded(
                                "table cell occupancy exceeded limit".to_string(),
                            )
                            .into());
                        }
                        if !occupied.insert((r, c)) {
                            self.diagnostics.push(Diagnostic::new(
                                "udf.overlapping_table_cells",
                                DiagnosticSeverity::Error,
                                DiagnosticCategory::Structure,
                                format!("{loc}.rows[{ri}].cells[{ci}]"),
                                format!("Overlapping table cells detected at grid ({r},{c})."),
                                format!(
                                    "Tablo ({r},{c}) hücresinde çakışan birleştirme tespit edildi."
                                ),
                            ));
                        }
                    }
                }

                let cell_borders = parse_udf_borders(cn).effective_with_fallback(&table_borders);
                let vertical_align = match cn
                    .attribute("align")
                    .map(str::to_ascii_lowercase)
                    .as_deref()
                {
                    Some("center") | Some("middle") => VerticalAlign::Center,
                    Some("bottom") => VerticalAlign::Bottom,
                    _ => VerticalAlign::Top,
                };
                let background = cn
                    .attribute("background")
                    .or_else(|| cn.attribute("fillColor"))
                    .and_then(|v| v.parse::<i32>().ok())
                    .map(Color::from_java_argb);

                let blocks = self.parse_blocks(
                    cn,
                    &format!("{loc}.rows[{ri}].cells[{ci}]"),
                    default_resolver,
                    table_depth + 1,
                )?;

                row.cells.push(TableCell {
                    grid_row: ri,
                    grid_col: col,
                    row_span,
                    col_span,
                    borders: cell_borders,
                    padding: Default::default(),
                    vertical_align,
                    background,
                    blocks,
                });

                col += col_span;
                max_col = max_col.max(col);
            }
            rows.push(row);
        }

        Ok(Table {
            name,
            column_count: max_col,
            column_widths,
            default_borders: table_borders,
            default_padding: Default::default(),
            rows,
        })
    }

    fn read_required_span(&mut self, node: Node<'_, '_>) -> Result<Option<String>> {
        if node.attribute("startOffset").is_none() || node.attribute("length").is_none() {
            return Err(UdfError::InvalidOffset {
                start: 0,
                length: 0,
                pool_len: self.utf16_map.total_utf16_units(),
            });
        }
        self.try_read_span(node)
    }

    fn try_read_span(&mut self, node: Node<'_, '_>) -> Result<Option<String>> {
        let start_attr = node.attribute("startOffset");
        let len_attr = node.attribute("length");
        match (start_attr, len_attr) {
            (None, None) => Ok(None),
            (Some(s), Some(l)) => {
                let start = s.parse::<usize>().map_err(|_| UdfError::NonNumericSpan)?;
                let length = l.parse::<usize>().map_err(|_| UdfError::NonNumericSpan)?;
                let sliced = self.utf16_map.slice(self.pool, start, length)?;
                // Guard against overlapping-span OOM amplification inside hostile content.xml.
                self.extracted_text_bytes = self.extracted_text_bytes.saturating_add(sliced.len());
                if self.extracted_text_bytes > self.max_extracted_text_bytes {
                    return Err(CoreError::SecurityLimitExceeded(
                        "cumulative extracted UDF text exceeded safe memory budget (possible overlapping-span bomb)"
                            .to_string(),
                    )
                    .into());
                }
                Ok(Some(sliced.to_string()))
            }
            _ => Err(UdfError::InvalidOffset {
                start: 0,
                length: 0,
                pool_len: self.utf16_map.total_utf16_units(),
            }),
        }
    }

    fn decode_image_resource(&mut self, encoded: &str, loc: &str) -> Option<(String, u32, u32)> {
        if encoded.len() > self.limits.max_image_bytes.saturating_mul(2) {
            self.diagnostics.push(Diagnostic::new(
                "udf.image_limit_exceeded",
                DiagnosticSeverity::Error,
                DiagnosticCategory::Security,
                loc.to_string(),
                "Encoded Base64 image exceeds configured security limit.",
                "Base64 kodlu görsel yapılandırılan güvenlik sınırını aşıyor.",
            ));
            return None;
        }
        let cleaned: String = encoded.chars().filter(|c| !c.is_whitespace()).collect();
        let bytes = BASE64_STD
            .decode(&cleaned)
            .or_else(|_| BASE64_NO_PAD.decode(&cleaned))
            .ok();
        let Some(bytes) = bytes else {
            self.diagnostics.push(Diagnostic::new(
                "udf.image_base64_invalid",
                DiagnosticSeverity::Error,
                DiagnosticCategory::Structure,
                loc.to_string(),
                "Embedded imageData is not valid Base64.",
                "Gömülü imageData geçerli Base64 değil.",
            ));
            return None;
        };

        if bytes.len() > self.limits.max_image_bytes
            || self.total_image_bytes.saturating_add(bytes.len())
                > self.limits.max_total_image_bytes
        {
            self.diagnostics.push(Diagnostic::new(
                "udf.image_budget_exceeded",
                DiagnosticSeverity::Error,
                DiagnosticCategory::Security,
                loc.to_string(),
                "Decoded image payload exceeds document image memory budget.",
                "Çözülen görsel verisi belge görsel bellek sınırını aşıyor.",
            ));
            return None;
        }

        let format = image::guess_format(&bytes).ok();
        let mut img_limits = image::Limits::default();
        img_limits.max_image_width = Some(self.limits.max_image_dimension);
        img_limits.max_image_height = Some(self.limits.max_image_dimension);
        img_limits.max_alloc =
            Some((self.limits.max_image_pixels.saturating_mul(4)).min(512 * 1024 * 1024));

        let (media_type, (px_w, px_h)) = match format {
            Some(fmt) => {
                let mut dim_reader =
                    image::ImageReader::with_format(std::io::Cursor::new(&bytes), fmt);
                dim_reader.limits(img_limits);
                let dims = dim_reader.into_dimensions().unwrap_or((0, 0));
                let mime = fmt.to_mime_type().to_string();
                (mime, dims)
            }
            None => ("application/octet-stream".to_string(), (0, 0)),
        };

        if px_w > self.limits.max_image_dimension
            || px_h > self.limits.max_image_dimension
            || (px_w as u64).saturating_mul(px_h as u64) > self.limits.max_image_pixels
        {
            self.diagnostics.push(Diagnostic::new(
                "udf.image_pixels_exceeded",
                DiagnosticSeverity::Error,
                DiagnosticCategory::Security,
                loc.to_string(),
                "Decoded image pixel dimensions exceed safety limit.",
                "Görsel piksel boyutları güvenlik sınırını aşıyor.",
            ));
            return None;
        }

        let mut hasher = Sha256::new();
        hasher.update(&bytes);
        let sha = format!("{:x}", hasher.finalize());
        let id = format!("img-{}", &sha[..16]);

        self.total_image_bytes = self.total_image_bytes.saturating_add(bytes.len());
        let final_id = self.doc.add_resource_dedup(ImageResource {
            id,
            sha256_hex: sha,
            media_type,
            bytes,
            pixel_width: px_w,
            pixel_height: px_h,
        });

        Some((final_id, px_w, px_h))
    }
}

/// Adjacent runs with the same address are one link: the writer splits a link at style changes.
fn push_link_run(inlines: &mut Vec<Inline>, url: &str, run: TextRun) {
    if let Some(Inline::Hyperlink(link)) = inlines.last_mut()
        && link.target == url
    {
        link.runs.push(run);
        return;
    }
    inlines.push(Inline::Hyperlink(Hyperlink {
        target: url.to_string(),
        runs: vec![run],
    }));
}

/// UYAP stores the page number as attributes of the header or footer. In the model it is a field
/// on the last line, where the editor draws it.
fn push_page_number(node: Node<'_, '_>, blocks: &mut Vec<Block>) {
    if node.attribute("pageNumber-spec").is_none() {
        return;
    }
    let style = TextStyle {
        font_family: node.attribute("pageNumber-fontFace").map(str::to_string),
        font_size_pt: attr_f64(node, "pageNumber-fontSize").filter(|&s| s > 0.0),
        foreground: node
            .attribute("pageNumber-color")
            .and_then(|v| v.parse::<i32>().ok())
            .map(Color::from_java_argb),
        ..TextStyle::default()
    };
    let mut inlines = Vec::new();
    let prefix = node.attribute("pageNumber-foreStr").unwrap_or_default();
    if !prefix.is_empty() {
        inlines.push(Inline::TextRun(TextRun {
            text: prefix.to_string(),
            style: style.clone(),
        }));
    }
    inlines.push(Inline::Field(FieldElement {
        name: "PAGE".to_string(),
        field_type: Some("page_number".to_string()),
        group_name: None,
        display_text: String::new(),
        style,
    }));
    let own_line = matches!(blocks.last(), Some(Block::Paragraph(p)) if p.inlines.is_empty());
    if own_line {
        blocks.pop();
    }
    blocks.push(Block::Paragraph(Paragraph {
        style: ParagraphStyle {
            alignment: Some(TextAlignment::Center),
            ..ParagraphStyle::default()
        },
        inlines,
        ..Paragraph::default()
    }));
}

fn parse_style_definition(node: Node<'_, '_>) -> StyleDefinition {
    StyleDefinition {
        name: node.attribute("name").unwrap_or_default().to_string(),
        description: node.attribute("description").map(ToString::to_string),
        based_on: None,
        text: parse_text_style(node),
        paragraph: parse_paragraph_style(node),
    }
}

fn parse_text_style(node: Node<'_, '_>) -> TextStyle {
    TextStyle {
        font_family: node.attribute("family").map(ToString::to_string),
        font_size_pt: attr_f64(node, "size").filter(|&s| s > 0.0),
        bold: attr_bool(node, "bold"),
        italic: attr_bool(node, "italic"),
        underline: attr_bool(node, "underline"),
        strikethrough: attr_bool(node, "strike"),
        foreground: node
            .attribute("foreground")
            .and_then(|v| v.parse::<i32>().ok())
            .map(Color::from_java_argb),
        background: node
            .attribute("background")
            .and_then(|v| v.parse::<i32>().ok())
            .map(Color::from_java_argb),
    }
}

fn parse_paragraph_style(node: Node<'_, '_>) -> ParagraphStyle {
    let alignment = match node.attribute("Alignment") {
        Some("0") => Some(TextAlignment::Left),
        Some("1") => Some(TextAlignment::Center),
        Some("2") => Some(TextAlignment::Right),
        Some("3") => Some(TextAlignment::Justify),
        _ => None,
    };

    let bulleted = attr_bool(node, "Bulleted").unwrap_or(false);
    let numbered = attr_bool(node, "Numbered").unwrap_or(false);
    let list = if bulleted || numbered {
        Some(ListItem {
            kind: if numbered {
                ListKind::Numbered
            } else {
                ListKind::Bulleted
            },
            level: node
                .attribute("ListLevel")
                .and_then(|v| v.parse::<u8>().ok())
                .unwrap_or(0),
            list_id: node.attribute("ListId").unwrap_or("1").to_string(),
            marker_style: node
                .attribute("NumberType")
                .or_else(|| node.attribute("BulletType"))
                .map(ToString::to_string),
        })
    } else {
        None
    };

    let tabs: Vec<TabStop> = node
        .attribute("TabSet")
        .map(parse_tab_set)
        .unwrap_or_default();

    let line_spacing = attr_f64(node, "LineSpacing")
        .filter(|&v| v > 0.0)
        .map(|v| LineSpacing::Multiplier(v + 1.0));

    // The editor puts the first line at `LeftIndent` and adds `Hanging` for the lines after it. Tab
    // stops count from `LeftIndent`. The model stores both the way Word does.
    let first_left = attr_f64(node, "LeftIndent");
    let hanging = attr_f64(node, "Hanging").filter(|&h| h > 0.0);
    let left_indent_pt = match hanging {
        Some(hanging) => Some(first_left.unwrap_or(0.0) + hanging),
        None => first_left,
    };
    let tabs = tabs
        .iter()
        .filter_map(|tab| tab.shifted(-first_left.unwrap_or(0.0)))
        .collect();

    ParagraphStyle {
        alignment,
        left_indent_pt,
        right_indent_pt: attr_f64(node, "RightIndent"),
        first_line_indent_pt: attr_f64(node, "FirstLineIndent"),
        hanging_indent_pt: hanging,
        space_before_pt: attr_f64(node, "SpaceAbove"),
        space_after_pt: attr_f64(node, "SpaceBelow"),
        line_spacing,
        page_break_before: false,
        keep_with_next: false,
        list,
        tabs,
    }
}

fn parse_tab_set(raw: &str) -> Vec<TabStop> {
    let mut out = Vec::new();
    for item in raw.split(',') {
        let parts: Vec<&str> = item.split(':').collect();
        if parts.len() != 3 {
            continue;
        }
        let Ok(pos) = parts[0].trim().parse::<f64>() else {
            continue;
        };
        if !pos.is_finite() || pos < 0.0 {
            continue;
        }
        let alignment = match parts[1].trim() {
            "1" => TabAlignment::Center,
            "2" => TabAlignment::Right,
            "3" => TabAlignment::Decimal,
            _ => TabAlignment::Left,
        };
        let leader = match parts[2].trim() {
            "1" => TabLeader::Dot,
            "2" => TabLeader::Dash,
            _ => TabLeader::None,
        };
        out.push(TabStop {
            position_pt: pos,
            alignment,
            leader,
        });
    }
    out
}

fn parse_udf_borders(node: Node<'_, '_>) -> CellBorders {
    let kind = node.attribute("border");
    let spec = node
        .attribute("borderSpec")
        .and_then(|v| v.parse::<u32>().ok());
    let width = attr_f64(node, "borderWidth")
        .filter(|&w| w > 0.0)
        .unwrap_or(0.5);
    let color = node
        .attribute("borderColor")
        .and_then(|v| v.parse::<i32>().ok())
        .map(Color::from_java_argb)
        .unwrap_or(Color::BLACK);
    let style = match node.attribute("borderStyle") {
        Some("borderStyle-dashed") | Some("dashed") => BorderStyle::Dashed,
        Some("borderStyle-dotted") | Some("dotted") => BorderStyle::Dotted,
        Some("borderStyle-double") | Some("double") => BorderStyle::Double,
        _ => BorderStyle::Single,
    };

    if matches!(kind, Some("borderNone")) {
        return CellBorders::none();
    }

    let edge = BorderEdge {
        style,
        width_pt: width,
        color,
    };

    if let Some(mask) = spec {
        // Verified UYAP Editor v5.4.20 borderSpec bitmask:
        // bit 0 (1) = enable bit (0 = fallback to all 4 sides, 1 = none)
        // bit 1 (2) = top, bit 2 (4) = right, bit 3 (8) = bottom, bit 4 (16) = left.
        if mask & 1 == 0 {
            return CellBorders::all(edge);
        }
        return CellBorders {
            top: Some(if mask & 2 != 0 {
                edge
            } else {
                BorderEdge::default()
            }),
            right: Some(if mask & 4 != 0 {
                edge
            } else {
                BorderEdge::default()
            }),
            bottom: Some(if mask & 8 != 0 {
                edge
            } else {
                BorderEdge::default()
            }),
            left: Some(if mask & 16 != 0 {
                edge
            } else {
                BorderEdge::default()
            }),
        };
    }

    if matches!(
        kind,
        Some("borderCell") | Some("borderTable") | Some("borderRow")
    ) {
        return CellBorders::all(edge);
    }

    CellBorders::default()
}

fn parse_document_properties(root: Node<'_, '_>, doc: &mut Document) {
    if root.tag_name().name() != "properties" {
        return;
    }
    for entry in root
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "entry")
    {
        if let Some(key) = entry.attribute("key") {
            let value = collect_node_text(entry);
            doc.metadata
                .custom_properties
                .insert(key.to_string(), value);
        }
    }
}

fn attr_f64(node: Node<'_, '_>, name: &str) -> Option<f64> {
    node.attribute(name)
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite())
}

fn attr_bool(node: Node<'_, '_>, name: &str) -> Option<bool> {
    node.attribute(name).and_then(|v| {
        if v.eq_ignore_ascii_case("true") {
            Some(true)
        } else if v.eq_ignore_ascii_case("false") {
            Some(false)
        } else {
            None
        }
    })
}
