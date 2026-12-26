//! Native parser for OpenDocument text (`.odt`) and spreadsheets (`.ods`).
//!
//! The package is read through [`SafeZipArchive`] and every XML part through bounded `roxmltree`
//! trees. Nothing outside the package is opened, and scripts are never evaluated.

mod drawing;
mod images;
mod lists;
mod notes;
mod pages;
mod sheet;
mod styles;
mod table;
mod text;
mod xml;

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use roxmltree::NodeId;
use udfora_core::{
    CoreError, DiagnosticCollector, SafeZipArchive, SecurityLimits, SourceFormat, ZipEntryPolicy,
};
use udfora_document::{Block, Document, Paragraph, SignatureInfo};

use crate::error::{ConvertError, Result};
use images::ImageStore;
use lists::ListTracker;
use notes::Notes;
use pages::Flow;
use styles::{Resolved, Scope, StyleSheet};
use xml::{
    CONFIG, DC, FORM, META, Ns, OFFICE, TEXT, XML, XNode, attr, child, elements, kind, parse_part,
    part_text, raw_text,
};

const CONTENT: &str = "content.xml";
const STYLES: &str = "styles.xml";
const MANIFEST: &str = "META-INF/manifest.xml";
const SIGNATURES: &str = "META-INF/documentsignatures.xml";

/// Parses an untrusted OpenDocument text file.
pub fn parse_odt_bytes(
    bytes: &[u8],
    limits: &SecurityLimits,
    diagnostics: &mut DiagnosticCollector,
) -> Result<Document> {
    parse_package(bytes, SourceFormat::Odt, limits, diagnostics)
}

/// Parses an untrusted OpenDocument spreadsheet: one section per visible sheet, showing the
/// displayed text of every cell.
pub fn parse_ods_bytes(
    bytes: &[u8],
    limits: &SecurityLimits,
    diagnostics: &mut DiagnosticCollector,
) -> Result<Document> {
    parse_package(bytes, SourceFormat::Ods, limits, diagnostics)
}

fn parse_package(
    bytes: &[u8],
    format: SourceFormat,
    limits: &SecurityLimits,
    diagnostics: &mut DiagnosticCollector,
) -> Result<Document> {
    let archive = SafeZipArchive::from_bytes(bytes, limits, ZipEntryPolicy::AllowSubdirectories)?;
    if is_encrypted(&archive, limits)? {
        return Err(ConvertError::EncryptedDocument);
    }

    let content_text = part_text(&archive, CONTENT, limits)?
        .ok_or_else(|| ConvertError::InvalidDocument(format!("missing {CONTENT}")))?;
    let content = parse_part(content_text, CONTENT, limits)?;
    let styles = part_text(&archive, STYLES, limits)?
        .map(|text| parse_part(text, STYLES, limits))
        .transpose()?;

    let body_name = if format == SourceFormat::Ods {
        "spreadsheet"
    } else {
        "text"
    };
    let body = child(content.root_element(), OFFICE, "body")
        .and_then(|b| child(b, OFFICE, body_name))
        .ok_or_else(|| {
            ConvertError::InvalidDocument(format!("{CONTENT} has no office:{body_name} body"))
        })?;

    let sheet = StyleSheet::load(
        content.root_element(),
        styles.as_ref().map(|s| s.root_element()),
    );
    let mut parser = Parser::new(&archive, limits, sheet, format);
    parser.read_metadata()?;
    parser.read_settings()?;
    parser.inspect_package(content.root_element());
    match format {
        SourceFormat::Ods => parser.spreadsheet(body)?,
        _ => parser.text_document(body)?,
    }
    parser.notes.report(diagnostics);
    Ok(parser.doc)
}

fn is_encrypted(archive: &SafeZipArchive, limits: &SecurityLimits) -> Result<bool> {
    if archive.contains("encrypted-package") || archive.contains("EncryptedPackage") {
        return Ok(true);
    }
    let Some(text) = part_text(archive, MANIFEST, limits)? else {
        return Ok(false);
    };
    Ok(match parse_part(text, MANIFEST, limits) {
        Ok(manifest) => manifest
            .descendants()
            .any(|n| n.tag_name().name() == "encryption-data"),
        // Old OpenOffice manifests carry a DOCTYPE, which is never parsed. A plain search is
        // enough here, because the answer can only stop the conversion, not start one.
        Err(ConvertError::InvalidDocument(_)) => text.contains("encryption-data"),
        Err(limit) => return Err(limit),
    })
}

/// Where a block is being read; decides about page breaks and page number fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Body,
    TextBox,
    Note,
    Header,
    Footer,
}

#[derive(Clone)]
struct Ctx {
    scope: Scope,
    place: Place,
    table_depth: usize,
    /// Spreadsheet cell style that supplies the text defaults.
    cell: Option<Rc<Resolved>>,
}

impl Ctx {
    fn body() -> Self {
        Self {
            scope: Scope::Body,
            place: Place::Body,
            table_depth: 0,
            cell: None,
        }
    }

    /// Only the top level of the body can break pages.
    fn is_flow(&self) -> bool {
        self.place == Place::Body && self.table_depth == 0
    }
}

struct Parser<'a> {
    archive: &'a SafeZipArchive,
    limits: &'a SecurityLimits,
    format: SourceFormat,
    styles: StyleSheet<'a>,
    doc: Document,
    notes: Notes,
    location: String,
    images: ImageStore,
    lists: ListTracker,
    /// Lists whose numbering is picked up again by a later list.
    continued_lists: HashSet<NodeId>,
    controls: HashMap<&'a str, XNode<'a>>,
    flow: Flow,
    footnotes: Vec<Block>,
    endnotes: Vec<Block>,
    note_count: usize,
    text_budget: usize,
    page_count: Option<usize>,
    page_number_elsewhere: bool,
    tabs_relative_to_indent: bool,
    turkish_document: bool,
}

impl<'a> Parser<'a> {
    fn new(
        archive: &'a SafeZipArchive,
        limits: &'a SecurityLimits,
        styles: StyleSheet<'a>,
        format: SourceFormat,
    ) -> Self {
        let prefix = if format == SourceFormat::Ods {
            "ods"
        } else {
            "odt"
        };
        let mut doc = Document::default();
        doc.metadata.source_format = Some(format);
        Self {
            archive,
            limits,
            format,
            styles,
            doc,
            notes: Notes::new(prefix),
            location: CONTENT.to_string(),
            images: ImageStore::default(),
            lists: ListTracker::default(),
            continued_lists: HashSet::new(),
            controls: HashMap::new(),
            flow: Flow::default(),
            footnotes: Vec::new(),
            endnotes: Vec::new(),
            note_count: 0,
            text_budget: limits.max_xml_bytes,
            page_count: None,
            page_number_elsewhere: false,
            tabs_relative_to_indent: true,
            turkish_document: false,
        }
    }

    fn note(&mut self, note: &'static notes::Note) {
        self.notes.add(note, &self.location);
    }

    fn note_many(&mut self, note: &'static notes::Note, count: usize) {
        self.notes.add_many(note, count, &self.location);
    }

    /// Repeat counts let a tiny file describe an endless text, so all output text is metered.
    fn spend_text(&mut self, bytes: usize) -> Result<()> {
        self.text_budget = self.text_budget.checked_sub(bytes).ok_or_else(|| {
            CoreError::SecurityLimitExceeded(format!(
                "expanded document text exceeds {} bytes",
                self.limits.max_xml_bytes
            ))
        })?;
        Ok(())
    }

    fn read_metadata(&mut self) -> Result<()> {
        if let Some(signature) = self.archive.get_bytes(SIGNATURES) {
            self.doc.metadata.signature = SignatureInfo {
                present: true,
                size_bytes: signature.len() as u64,
            };
        }
        let Some(text) = part_text(self.archive, "meta.xml", self.limits)? else {
            return Ok(());
        };
        let xml = parse_part(text, "meta.xml", self.limits)?;
        let Some(meta) = child(xml.root_element(), OFFICE, "meta") else {
            return Ok(());
        };
        let value = |ns: &str, local: &str| {
            child(meta, ns, local)
                .map(raw_text)
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty())
        };
        let metadata = &mut self.doc.metadata;
        metadata.title = value(DC, "title");
        metadata.subject = value(DC, "subject");
        metadata.language = value(DC, "language");
        // `dc:creator` is only the person who saved the file last.
        metadata.author = value(META, "initial-creator").or_else(|| value(DC, "creator"));
        self.turkish_document = metadata
            .language
            .as_deref()
            .is_some_and(|l| l.starts_with("tr") || l.starts_with("az"));
        self.page_count = child(meta, META, "document-statistic")
            .and_then(|s| attr(s, META, "page-count"))
            .and_then(|v| v.parse().ok());
        Ok(())
    }

    fn read_settings(&mut self) -> Result<()> {
        let Some(text) = part_text(self.archive, "settings.xml", self.limits)? else {
            return Ok(());
        };
        let xml = parse_part(text, "settings.xml", self.limits)?;
        self.tabs_relative_to_indent = !xml.descendants().any(|n| {
            attr(n, CONFIG, "name") == Some("TabsRelativeToIndent") && n.text() == Some("false")
        });
        Ok(())
    }

    /// Collects facts that must be known before the body is read, and reports ignored scripts.
    fn inspect_package(&mut self, content: XNode<'a>) {
        let has_script_files = self.archive.entry_names().iter().any(|name| {
            (name.starts_with("Basic/") || name.starts_with("Scripts/")) && !name.ends_with('/')
        });
        let mut has_inline_script = false;
        let mut list_ids: HashMap<&str, NodeId> = HashMap::new();
        let mut previous_list = None;
        for node in content.descendants().filter(XNode::is_element) {
            match kind(node) {
                (Ns::Office, "script" | "event-listeners") => has_inline_script = true,
                (Ns::Text, "list") if !has_list_ancestor(node) => {
                    if let Some(id) = attr(node, TEXT, "continue-list") {
                        self.continued_lists.extend(list_ids.get(id));
                    } else if attr(node, TEXT, "continue-numbering") == Some("true") {
                        self.continued_lists.extend(previous_list);
                    }
                    if let Some(id) = attr(node, XML, "id") {
                        list_ids.insert(id, node.id());
                    }
                    previous_list = Some(node.id());
                }
                _ if node.tag_name().namespace() == Some(FORM) => {
                    for id in [attr(node, XML, "id"), attr(node, FORM, "id")]
                        .into_iter()
                        .flatten()
                    {
                        self.controls.insert(id, node);
                    }
                }
                _ => {}
            }
        }
        if has_script_files || has_inline_script {
            self.note(&notes::MACROS_IGNORED);
        }
    }

    fn text_document(&mut self, body: XNode<'a>) -> Result<()> {
        let ctx = Ctx::body();
        let mut blocks = Vec::new();
        for (index, node) in elements(body).enumerate() {
            self.location = format!("body[{index}]");
            self.block(node, &ctx, &mut blocks)?;
        }
        self.location = STYLES.to_string();
        let leftovers = self.page_furniture(&mut blocks)?;
        self.location = CONTENT.to_string();
        self.append_notes(&mut blocks);
        blocks.extend(leftovers);
        self.doc.body = blocks;
        Ok(())
    }

    fn append_notes(&mut self, blocks: &mut Vec<Block>) {
        for (notes, label) in [
            (
                std::mem::take(&mut self.footnotes),
                "--- Dipnotlar / Footnotes ---",
            ),
            (
                std::mem::take(&mut self.endnotes),
                "--- Sonnotlar / Endnotes ---",
            ),
        ] {
            if !notes.is_empty() {
                blocks.push(divider(label));
                blocks.extend(notes);
            }
        }
    }
}

/// Heading for content that Udfora had to move to the end of the document.
fn divider(label: &str) -> Block {
    Block::Paragraph(Paragraph::from_text(label))
}

fn has_list_ancestor(node: XNode<'_>) -> bool {
    node.ancestors()
        .skip(1)
        .any(|n| kind(n) == (Ns::Text, "list"))
}
