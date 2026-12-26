//! XLSX workbooks, read directly from the archive.
//!
//! The output shows what Excel prints: displayed values (never formulas), print areas, visible
//! rows and sheets only. Whatever is left out or cannot be shown is reported.

mod calendar;
mod decimal;
mod display;
mod drawing;
mod findings;
mod header_footer;
mod layout;
mod number_format;
mod package;
mod pictures;
mod refs;
mod sheet;
mod styles;
mod table;

use std::collections::{BTreeMap, HashMap};

use roxmltree::Node;
use udfora_core::{
    DiagnosticCollector, SafeZipArchive, SecurityLimits, SourceFormat, ZipEntryPolicy,
};
use udfora_document::{Block, Document, PageLayout, Paragraph, UnsupportedElement};

use crate::error::Result;
use display::{Display, Displayer, Kind};
use drawing::{DrawingReader, Floating, read_comments};
use findings::Report;
use header_footer::{SheetHeaders, page_number_footer};
use layout::{PrintNames, SheetLayout, covered_cells};
use number_format::Conventions;
use package::{
    Package, Relationships, child, elements, integer, invalid, is_true, limit, relation_id,
};
use pictures::PictureStore;
use refs::Range;
use sheet::{RichText, Sheet, Value, collect_text, rich_text};
use styles::{Colors, Styles, Theme};

/// Links and print areas can each name huge ranges; these caps bound the work they cause.
const MAX_LINK_STEPS: usize = 5_000_000;
const MAX_PRINT_AREAS: usize = 256;

pub fn parse_xlsx_bytes(
    bytes: &[u8],
    limits: &SecurityLimits,
    diagnostics: &mut DiagnosticCollector,
) -> Result<Document> {
    let archive = SafeZipArchive::from_bytes(bytes, limits, ZipEntryPolicy::AllowSubdirectories)?;
    let package = Package::new(&archive, limits);
    let mut report = Report::new(diagnostics);
    let mut document = Document::default();
    document.metadata.source_format = Some(SourceFormat::Xlsx);

    let workbook = Workbook::open(&package, &mut document, &mut report)?;
    let pieces = workbook.convert_sheets(&mut document, &mut report)?;
    assemble(&mut document, pieces, &mut report);
    report.flush();
    Ok(document)
}

struct SheetEntry {
    name: String,
    hidden: bool,
    relation: String,
    print_area: Option<String>,
    print_titles: Option<String>,
}

struct Workbook<'a> {
    package: &'a Package<'a>,
    relationships: Relationships,
    sheets: Vec<SheetEntry>,
    theme: Theme,
    styles: Styles,
    shared: Vec<RichText>,
    conventions: Conventions,
    date1904: bool,
    recalculates_on_load: bool,
}

/// The finished output of one sheet.
struct Piece {
    blocks: Vec<Block>,
    headers: SheetHeaders,
    layout: PageLayout,
}

impl<'a> Workbook<'a> {
    fn open(
        package: &'a Package<'a>,
        document: &mut Document,
        report: &mut Report<'_>,
    ) -> Result<Self> {
        let has_macros = package.archive.iter().any(|(name, _)| {
            let name = name.to_ascii_lowercase();
            name.ends_with("vbaproject.bin") || name.starts_with("xl/macrosheets/")
        });
        if has_macros {
            report.note(&findings::MACROS, "vbaProject.bin");
        }

        let part = package
            .relationships("")?
            .into_values()
            .find(|r| r.kind == "officeDocument" && !r.external)
            .map_or_else(|| "xl/workbook.xml".to_string(), |r| r.target);
        let text = package
            .text(&part)?
            .ok_or_else(|| invalid("missing xl/workbook.xml"))?;
        let xml = package.parse(text, &part)?;
        let root = xml.root_element();
        let relationships = package.relationships(&part)?;
        let part_of = |kind: &str| {
            relationships
                .values()
                .find(|r| r.kind == kind && !r.external)
                .map(|r| r.target.as_str())
        };
        if part_of("externalLink").is_some() {
            report.note(&findings::EXTERNAL_WORKBOOKS, "externalLinks");
        }

        let theme = Theme::parse(package, part_of("theme"))?;
        let mut styles = Styles::parse(package, part_of("styles"), &theme)?;
        let shared = match part_of("sharedStrings") {
            Some(part) => {
                shared_strings(package, part, &Colors::new(&theme, styles.indexed_colors()))?
            }
            None => Vec::new(),
        };
        let language = read_properties(package, document)?;
        let properties = child(root, "workbookPr");
        let turkish_evidence = language.as_deref().is_some_and(|l| l.starts_with("tr"))
            || theme.name == "Office Teması"
            || properties.and_then(|p| p.attribute("codeName")) == Some("BuÇalışmaKitabı")
            || styles.turkish_style_names
            || styles.formats_mention_turkish()
            || turkish_application(package)?;
        let english_evidence = language.as_deref().is_some_and(|l| l.starts_with("en"));
        let conventions = decide_conventions(turkish_evidence, english_evidence);
        styles.resolve_formats(conventions);

        Ok(Self {
            package,
            sheets: sheet_entries(root),
            theme,
            styles,
            shared,
            conventions,
            date1904: properties.is_some_and(|p| is_true(p, "date1904")),
            recalculates_on_load: child(root, "calcPr")
                .is_some_and(|c| is_true(c, "fullCalcOnLoad")),
            relationships,
        })
    }

    fn convert_sheets(
        &self,
        document: &mut Document,
        report: &mut Report<'_>,
    ) -> Result<Vec<Piece>> {
        let limits = self.package.limits;
        let mut pictures = PictureStore::default();
        let mut objects_seen = 0usize;
        let mut cell_budget = limits.max_table_cells;
        let mut displayer = Displayer {
            styles: &self.styles,
            shared: &self.shared,
            conventions: self.conventions,
            date1904: self.date1904,
            text_budget: limits.max_xml_bytes,
        };
        let mut pieces = Vec::new();
        let mut shows_numbers = false;

        for (index, entry) in self.sheets.iter().enumerate() {
            report.enter_sheet(index + 1);
            if entry.hidden {
                report.note(&findings::HIDDEN_SHEET, "sheet");
                continue;
            }
            let relation = self
                .relationships
                .get(&entry.relation)
                .filter(|r| !r.external)
                .ok_or_else(|| invalid("a sheet has no worksheet part"))?;
            match relation.kind.as_str() {
                "worksheet" => {}
                "chartsheet" => {
                    report.note(&findings::CHART_SHEET, "chartsheet");
                    continue;
                }
                // Excel 4 macro sheets and dialog sheets hold code, not a document.
                _ => {
                    report.note(&findings::MACROS, "sheet");
                    continue;
                }
            }

            let colors = Colors::new(&self.theme, self.styles.indexed_colors());
            let sheet = Sheet::parse(
                self.package,
                &relation.target,
                &self.styles,
                &colors,
                self.date1904,
                report,
            )?;
            if self.recalculates_on_load && sheet.has_formulas {
                report.note(&findings::STALE_RESULTS, "calcPr");
            }
            let relationships = self.package.relationships(&relation.target)?;
            let mut displays = collect_displays(&sheet, &mut displayer, report)?;
            shows_numbers |= displays.values().any(|d| d.kind == Kind::Number);
            apply_links(&sheet, &relationships, &mut displays, report)?;

            let mut floating: Vec<Floating> = Vec::new();
            for id in &sheet.drawings {
                let Some(target) = relationships.get(id).filter(|r| !r.external) else {
                    report.note(&findings::DRAWING_OBJECT, "drawing");
                    continue;
                };
                let mut reader = DrawingReader {
                    package: self.package,
                    theme: &self.theme,
                    pictures: &mut pictures,
                    report,
                    objects_seen: &mut objects_seen,
                };
                floating.extend(reader.read(&target.target, &sheet)?);
            }

            let print = print_names(entry, report)?;
            let mut blocks = SheetLayout {
                sheet: &sheet,
                styles: &self.styles,
                displays: &displays,
                print: &print,
                cell_budget: &mut cell_budget,
                report,
            }
            .build(floating)?;
            self.append_annotations(&sheet, &relationships, &mut blocks, report)?;
            if blocks.is_empty() {
                continue;
            }
            pieces.push(Piece {
                blocks,
                headers: SheetHeaders::read(
                    &sheet.print,
                    &entry.name,
                    &self.styles.default_font().style,
                    &self.theme,
                    report,
                ),
                layout: sheet.print.layout,
            });
        }
        report.leave_sheet();
        if shows_numbers && self.conventions == Conventions::Turkish {
            report.note(&findings::REGION_TURKISH, "workbook");
        }
        document.resources = pictures.resources;
        Ok(pieces)
    }

    fn append_annotations(
        &self,
        sheet: &Sheet,
        relationships: &Relationships,
        blocks: &mut Vec<Block>,
        report: &mut Report<'_>,
    ) -> Result<()> {
        let internal = |kind: &str| {
            relationships
                .values()
                .find(|r| r.kind == kind && !r.external)
                .map(|r| r.target.as_str())
        };
        if internal("pivotTable").is_some() {
            report.note(&findings::PIVOT_TABLE, "pivotTable");
            blocks.push(Block::Unsupported(UnsupportedElement {
                source_tag: "pivotTableDefinition".to_string(),
                reason: "pivot source data is not part of the visible sheet".to_string(),
                fallback_text: None,
            }));
        }
        if let Some(part) = internal("comments") {
            let comments = read_comments(self.package, part)?;
            if comments.is_empty() {
                return Ok(());
            }
            if sheet.print.prints_comments {
                report.note(&findings::COMMENTS_APPENDED, "comments");
                blocks.extend(comments.into_iter().map(|(cell, text)| {
                    Block::Paragraph(Paragraph::from_text(format!("{cell}: {text}")))
                }));
            } else {
                for (cell, _) in &comments {
                    report.note(&findings::COMMENTS, cell);
                }
            }
        }
        Ok(())
    }
}

/// Excel takes separators, date order and month names from the computer, not from the file. The
/// file still often shows where it comes from: its language property, names that Excel writes in
/// the language of its interface, or number formats tagged as Turkish. Turkish conventions are
/// used only on such evidence. Text that merely looks Turkish does not count, because it says
/// nothing about how the numbers were shown.
fn decide_conventions(turkish: bool, english: bool) -> Conventions {
    match (turkish, english) {
        (true, false) => Conventions::Turkish,
        (false, true) => Conventions::English,
        _ => Conventions::Unstated,
    }
}

/// Excel lists its sheets in `app.xml` under a heading in its interface language.
fn turkish_application(package: &Package<'_>) -> Result<bool> {
    Ok(package
        .text("docProps/app.xml")?
        .is_some_and(|text| text.contains("Çalışma Sayfaları")))
}

/// Fills the document metadata and returns the language the file declares.
fn read_properties(package: &Package<'_>, document: &mut Document) -> Result<Option<String>> {
    let Some(text) = package.text("docProps/core.xml")? else {
        return Ok(None);
    };
    let xml = package.parse(text, "docProps/core.xml")?;
    for node in elements(xml.root_element()) {
        let value = Some(collect_text(node).trim().to_string()).filter(|v| !v.is_empty());
        match node.tag_name().name() {
            "title" => document.metadata.title = value,
            "creator" => document.metadata.author = value,
            "subject" => document.metadata.subject = value,
            "language" => document.metadata.language = value,
            _ => {}
        }
    }
    Ok(document
        .metadata
        .language
        .as_ref()
        .map(|l| l.to_ascii_lowercase()))
}

fn shared_strings(package: &Package<'_>, part: &str, colors: &Colors<'_>) -> Result<Vec<RichText>> {
    let Some(text) = package.text(part)? else {
        return Ok(Vec::new());
    };
    let xml = package.parse(text, part)?;
    Ok(elements(xml.root_element())
        .filter(|n| n.tag_name().name() == "si")
        .map(|item| rich_text(item, colors))
        .collect())
}

fn sheet_entries(workbook: Node<'_, '_>) -> Vec<SheetEntry> {
    let mut sheets: Vec<SheetEntry> = child(workbook, "sheets")
        .into_iter()
        .flat_map(elements)
        .map(|node| SheetEntry {
            name: node.attribute("name").unwrap_or_default().to_string(),
            hidden: matches!(node.attribute("state"), Some("hidden" | "veryHidden")),
            relation: relation_id(node, "id").unwrap_or_default().to_string(),
            print_area: None,
            print_titles: None,
        })
        .collect();
    for name in child(workbook, "definedNames")
        .into_iter()
        .flat_map(elements)
    {
        let Some(sheet) = integer(name, "localSheetId").and_then(|i| sheets.get_mut(i as usize))
        else {
            continue;
        };
        match name.attribute("name") {
            Some("_xlnm.Print_Area") => sheet.print_area = Some(collect_text(name)),
            Some("_xlnm.Print_Titles") => sheet.print_titles = Some(collect_text(name)),
            _ => {}
        }
    }
    sheets
}

fn print_names(entry: &SheetEntry, report: &mut Report<'_>) -> Result<PrintNames> {
    let mut names = PrintNames::default();
    if let Some(text) = &entry.print_area {
        match parse_references(text) {
            Some(areas) if areas.len() > MAX_PRINT_AREAS => {
                return Err(limit("XLSX sheet has too many print areas"));
            }
            Some(areas) => names.areas = areas,
            None => report.note(&findings::PRINT_AREA_UNREADABLE, "Print_Area"),
        }
    }
    if let Some(text) = &entry.print_titles {
        match parse_references(text) {
            Some(ranges) => {
                for range in ranges {
                    // `$A:$B` spans every row, `$1:$3` every column.
                    if range.bottom - range.top == refs::MAX_ROWS - 1 {
                        names.title_columns = Some((range.left, range.right));
                    } else {
                        names.title_rows = Some((range.top, range.bottom));
                    }
                }
            }
            None => report.note(&findings::PRINT_AREA_UNREADABLE, "Print_Titles"),
        }
    }
    Ok(names)
}

/// Splits `'Sayfa, 1'!$A$1:$B$9,'Sayfa, 1'!$D:$E` into ranges; any formula gives `None`.
fn parse_references(text: &str) -> Option<Vec<Range>> {
    let mut quoted = false;
    text.split(|c: char| {
        quoted ^= c == '\'';
        c == ',' && !quoted
    })
    .map(|part| Range::parse(part.rsplit('!').next()?))
    .collect()
}

/// Displayed content by the cell where it becomes visible.
fn collect_displays(
    sheet: &Sheet,
    displayer: &mut Displayer<'_>,
    report: &mut Report<'_>,
) -> Result<BTreeMap<(u32, u32), Display>> {
    let covered = covered_cells(sheet)?;
    let anchors: HashMap<(u32, u32), &Range> =
        sheet.merges.iter().map(|m| ((m.top, m.left), m)).collect();
    let mut displays = BTreeMap::new();
    for (&position, cell) in &sheet.cells {
        if cell.value == Value::Blank {
            continue;
        }
        if covered.contains(&position) {
            report.note_cell(&findings::VALUE_UNDER_MERGE, position);
            continue;
        }
        let (row, col) = position;
        let shown_at = match anchors.get(&position) {
            Some(merge) => sheet.first_visible(merge),
            None if sheet.rows.is_hidden(row) || sheet.columns.is_hidden(col) => None,
            None => Some(position),
        };
        let Some(shown_at) = shown_at else {
            report.note_cell(&findings::HIDDEN_CELLS, position);
            continue;
        };
        if let Some(display) = displayer.display(cell, position, sheet.show_zeros, report)? {
            displays.insert(shown_at, display);
        }
    }
    Ok(displays)
}

fn apply_links(
    sheet: &Sheet,
    relationships: &Relationships,
    displays: &mut BTreeMap<(u32, u32), Display>,
    report: &mut Report<'_>,
) -> Result<()> {
    let mut steps = 0usize;
    for link in &sheet.links {
        let range = link.range;
        let target = link
            .relation
            .as_ref()
            .and_then(|id| relationships.get(id))
            .filter(|r| r.external);
        let Some(target) = target else {
            report.note_cell(&findings::LINK_DROPPED, (range.top, range.left));
            continue;
        };
        for (position, display) in
            displays.range_mut((range.top, range.left)..=(range.bottom, range.right))
        {
            steps += 1;
            if steps > MAX_LINK_STEPS {
                return Err(limit("XLSX hyperlink ranges are too large"));
            }
            if range.contains(position.0, position.1) {
                display.link_to(&target.target);
            }
        }
    }
    Ok(())
}

fn assemble(document: &mut Document, pieces: Vec<Piece>, report: &mut Report<'_>) {
    let Some(first) = pieces.first() else {
        report.note(&findings::NOTHING_VISIBLE, "workbook");
        return;
    };
    document.page_layout = first.layout.clone();
    let shared = pieces
        .iter()
        .all(|p| p.headers == first.headers)
        .then(|| first.headers.clone());
    let numbered = pieces.iter().any(|p| p.headers.has_page_number());
    let mut moved = false;
    let mut previous: Option<PageLayout> = None;
    for piece in pieces {
        let width = piece.layout.printable_width_pt();
        if let Some(previous) = &previous {
            document.body.push(if *previous == piece.layout {
                Block::PageBreak
            } else {
                Block::SectionBreak(piece.layout.clone())
            });
        }
        let (mut before, mut after) = piece.headers.first_page_blocks(width);
        if shared.is_none() {
            let (header, footer) = piece.headers.body_blocks(width);
            before.extend(header);
            after.extend(footer);
        }
        moved |= !before.is_empty() || !after.is_empty();
        document.body.extend(before);
        document.body.extend(piece.blocks);
        document.body.extend(after);
        previous = Some(piece.layout);
    }
    if moved {
        report.note(&findings::HEADER_IN_BODY, "headerFooter");
    }
    match shared {
        Some(headers) => {
            let width = document.page_layout.printable_width_pt();
            (document.headers, document.footers) = headers.into_sections(width, report);
        }
        None if numbered => document.footers = vec![page_number_footer()],
        None => {}
    }
}
