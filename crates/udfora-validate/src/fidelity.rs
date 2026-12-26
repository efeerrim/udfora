use std::collections::BTreeMap;

use udfora_core::{Diagnostic, DiagnosticCategory, DiagnosticCollector, DiagnosticSeverity};
use udfora_document::{
    Block, CellBorders, Document, HeaderFooterSection, Hyperlink, Inline, Table, TableCell,
};
use udfora_udf::{
    is_page_number_field, is_page_total_field, to_uyap_text, uyap_link_url, without_page_numbers,
};
use unicode_normalization::UnicodeNormalization;

use crate::report::FidelityValidationReport;

// Strictly Turkish diacritic characters (excludes ASCII 'I' to prevent false matches with English prose).
const TURKISH_DIACRITICS: &[char] = &['ç', 'ğ', 'ı', 'İ', 'ö', 'ş', 'ü', 'Ç', 'Ğ', 'Ö', 'Ş', 'Ü'];

/// Compares a source intermediate `Document` against a round-tripped output UDF `Document`
/// to verify content, order, Turkish character histogram, table structure, per-cell border edges,
/// images, links, page breaks, and page-geometry fidelity.
///
/// The comparison allows for exactly what UYAP cannot represent and the writer reports: characters
/// written as text, one header and footer per document, and vertical merges drawn as open cells.
pub fn compare_document_fidelity(
    source: &Document,
    output: &Document,
    diagnostics: &mut DiagnosticCollector,
) -> FidelityValidationReport {
    let src_stats = source.stats();
    let out_stats = output.stats();
    let expected = Expected::new(source, output);

    let src_body = expected.body_text();
    let out_body = words(&blocks_text(&output.body, None));
    let (body_ratio, body_exact) = compute_ordered_text_preservation(&src_body, &out_body);
    let src_bands = expected.band_words();
    let out_bands = output_band_words(output);
    let bands = compare_band_words(&src_bands, &out_bands, &band_totals(source));
    let src_body_words = src_body.split_whitespace().count();
    let src_words = src_body_words + src_bands.len();
    let text_order_preserved = body_exact && bands.exact;
    let text_preservation_ratio = if text_order_preserved || src_words == 0 {
        body_ratio
    } else {
        (body_ratio * src_body_words as f64 + bands.found as f64) / src_words as f64
    };
    let text_ok = text_preservation_ratio >= 0.995 && text_order_preserved;
    if !text_ok {
        diagnostics.push(Diagnostic::new(
            "fidelity.text_loss_detected",
            DiagnosticSeverity::Error,
            DiagnosticCategory::Fidelity,
            "document.text",
            format!(
                "Ordered text preservation failed (ratio {:.1}%, exact sequence match: {text_order_preserved}); source text was lost, changed, duplicated, or reordered.",
                text_preservation_ratio * 100.0
            ),
            format!(
                "Sıralı metin koruma doğrulaması başarısız (oran %{:.1}, tam dizi eşleşmesi: {text_order_preserved}); kaynak metinde kayıp, değişiklik, yineleme veya sıra bozulması tespit edildi.",
                text_preservation_ratio * 100.0
            ),
        ));
    }

    let src_hist = turkish_char_histogram(&src_body, &src_bands);
    let out_hist = turkish_char_histogram(&out_body, &out_bands);
    let turkish_chars_source: usize = src_hist.values().sum();
    let turkish_chars_output: usize = out_hist.values().sum();
    let mut turkish_char_mismatches = Vec::new();
    for &ch in TURKISH_DIACRITICS {
        let sc = src_hist.get(&ch).copied().unwrap_or(0);
        let oc = out_hist.get(&ch).copied().unwrap_or(0);
        if sc != oc {
            turkish_char_mismatches.push(format!("'{ch}': {sc}->{oc}"));
        }
    }
    let turkish_chars_preserved = turkish_char_mismatches.is_empty();
    if !turkish_chars_preserved {
        diagnostics.push(Diagnostic::new(
            "fidelity.turkish_chars_mismatch",
            DiagnosticSeverity::Error,
            DiagnosticCategory::Fidelity,
            "document.text",
            format!(
                "Turkish diacritic character counts changed: {}",
                turkish_char_mismatches.join(", ")
            ),
            format!(
                "Türkçe özel karakter sayıları değişti: {}",
                turkish_char_mismatches.join(", ")
            ),
        ));
    }

    let tables = expected.compare_tables(output);
    let table_structure_ok = tables.mismatches == 0;
    if !table_structure_ok {
        diagnostics.push(Diagnostic::new(
            "fidelity.table_structure_mismatch",
            DiagnosticSeverity::Error,
            DiagnosticCategory::Fidelity,
            "document.tables",
            format!(
                "Table structure changed during conversion (tables {}->{}, rows {}->{}, cells {}->{}, merged {}->{}).",
                src_stats.tables,
                out_stats.tables,
                src_stats.table_rows,
                out_stats.table_rows,
                src_stats.table_cells,
                out_stats.table_cells,
                src_stats.merged_cells,
                out_stats.merged_cells
            ),
            format!(
                "Dönüştürme sırasında tablo yapısı değişti (tablo {}->{}, satır {}->{}, hücre {}->{}, birleştirilmiş {}->{}).",
                src_stats.tables,
                out_stats.tables,
                src_stats.table_rows,
                out_stats.table_rows,
                src_stats.table_cells,
                out_stats.table_cells,
                src_stats.merged_cells,
                out_stats.merged_cells
            ),
        ));
    }

    // Lines are compared cell by cell: a missing line in one table cannot be offset by another.
    let source_table_border_edges = tables.expected_edges;
    let output_table_border_edges = tables.found_edges;
    let table_borders_preserved = output_table_border_edges == source_table_border_edges;
    if !table_borders_preserved {
        diagnostics.push(Diagnostic::new(
            "fidelity.table_borders_missing",
            DiagnosticSeverity::Error,
            DiagnosticCategory::Fidelity,
            "document.tables",
            format!(
                "Visible cell border edges were lost during conversion ({source_table_border_edges} -> {output_table_border_edges} edges)."
            ),
            format!(
                "Dönüştürme sırasında görünür hücre kenarlık çizgileri kayboldu ({source_table_border_edges} -> {output_table_border_edges} kenar)."
            ),
        ));
    }

    let source_images = expected.image_count();
    let pixels_preserved = expected.images_match(output);
    let placement_preserved = source.metadata.rendered_dpi.is_none()
        || visual_page_layout_matches(&source.body, &output.body);
    let images_preserved = pixels_preserved && placement_preserved;
    if !placement_preserved {
        diagnostics.push(Diagnostic::new(
            "fidelity.visual_page_layout",
            DiagnosticSeverity::Error,
            DiagnosticCategory::Fidelity,
            "document.images",
            "Page image size or spacing changed during serialization. Check for shifted content.",
            "UDF yazılırken sayfa görsellerinin boyutu veya aralığı değişti. İçerik kaymış olabilir.",
        ));
    }
    if !pixels_preserved {
        diagnostics.push(Diagnostic::new(
            "fidelity.image_count_mismatch",
            DiagnosticSeverity::Error,
            DiagnosticCategory::Fidelity,
            "document.images",
            format!(
                "Pictures were lost, changed or reordered during conversion ({source_images} -> {}).",
                out_stats.images
            ),
            format!(
                "Dönüştürme sırasında görseller kayboldu, değişti veya yer değiştirdi ({source_images} -> {}).",
                out_stats.images
            ),
        ));
    }

    let source_links = links(source);
    let output_links = links(output);
    let hyperlinks_preserved = expected.links_match(&output_links);
    if !hyperlinks_preserved {
        diagnostics.push(Diagnostic::new(
            "fidelity.hyperlink_lost",
            DiagnosticSeverity::Error,
            DiagnosticCategory::Fidelity,
            "document.hyperlinks",
            "The address or the text of a web or e-mail link changed during conversion.",
            "Dönüştürme sırasında bir web veya e-posta bağlantısının adresi ya da metni değişti.",
        ));
    }

    // Margins check (error if > 2pt drift, warning if > 0.5pt drift).
    let max_margin_diff = [
        (source.page_layout.margins.left_pt - output.page_layout.margins.left_pt).abs(),
        (source.page_layout.margins.right_pt - output.page_layout.margins.right_pt).abs(),
        (source.page_layout.margins.top_pt - output.page_layout.margins.top_pt).abs(),
        (source.page_layout.margins.bottom_pt - output.page_layout.margins.bottom_pt).abs(),
    ]
    .into_iter()
    .fold(0.0_f64, f64::max);
    let margins_preserved = max_margin_diff <= 0.5;
    if !margins_preserved {
        diagnostics.push(Diagnostic::new(
            "fidelity.margins_mismatch",
            if max_margin_diff > 2.0 {
                DiagnosticSeverity::Error
            } else {
                DiagnosticSeverity::Warning
            },
            DiagnosticCategory::Fidelity,
            "properties.pageFormat",
            format!("Output page margins drifted by up to {max_margin_diff:.2} pt from source."),
            format!(
                "Çıktı sayfa kenar boşlukları kaynaktan en fazla {max_margin_diff:.2} pt saptı."
            ),
        ));
    }

    // Dimensions check (note A4 coercion produces an explicit compatibility warning in writer).
    let dimensions_preserved = (source.page_layout.width_pt - output.page_layout.width_pt).abs()
        <= 1.0
        && (source.page_layout.height_pt - output.page_layout.height_pt).abs() <= 1.0;
    if !dimensions_preserved {
        diagnostics.push(Diagnostic::new(
            "fidelity.page_dimensions_mismatch",
            DiagnosticSeverity::Warning,
            DiagnosticCategory::Fidelity,
            "properties.pageFormat",
            format!(
                "Page dimensions changed ({:.1}x{:.1} -> {:.1}x{:.1} pt).",
                source.page_layout.width_pt,
                source.page_layout.height_pt,
                output.page_layout.width_pt,
                output.page_layout.height_pt
            ),
            format!(
                "Sayfa boyutları değişti ({:.1}x{:.1} -> {:.1}x{:.1} pt).",
                source.page_layout.width_pt,
                source.page_layout.height_pt,
                output.page_layout.width_pt,
                output.page_layout.height_pt
            ),
        ));
    }

    let orientation_preserved = source.page_layout.orientation == output.page_layout.orientation;
    if !orientation_preserved {
        diagnostics.push(Diagnostic::new(
            "fidelity.orientation_mismatch",
            DiagnosticSeverity::Error,
            DiagnosticCategory::Fidelity,
            "properties.pageFormat",
            "Page orientation did not match between source and output UDF.",
            "Sayfa yönelimi kaynak ve çıktı UDF arasında eşleşmedi.",
        ));
    }

    let source_breaks = page_boundaries(&source.body, expected.leading_blocks());
    let output_breaks = page_boundaries(&output.body, &[]);
    let page_breaks_ok = source_breaks == output_breaks;
    if !page_breaks_ok {
        diagnostics.push(Diagnostic::new(
            "fidelity.page_break_mismatch",
            DiagnosticSeverity::Error,
            DiagnosticCategory::Fidelity,
            "document.page_breaks",
            format!(
                "The number or position of explicit body page breaks changed ({} -> {}).",
                source_breaks.len(),
                output_breaks.len()
            ),
            format!(
                "Belge gövdesindeki açık sayfa sonlarının sayısı veya yeri değişti ({} -> {}).",
                source_breaks.len(),
                output_breaks.len()
            ),
        ));
    }

    let potential_overflow_detected = has_image_overflow(output);

    let acceptable = text_ok
        && page_breaks_ok
        && turkish_chars_preserved
        && table_structure_ok
        && table_borders_preserved
        && images_preserved
        && hyperlinks_preserved
        && orientation_preserved
        && max_margin_diff <= 2.0
        && !potential_overflow_detected;

    FidelityValidationReport {
        acceptable,
        text_preservation_ratio,
        text_order_preserved,
        turkish_chars_source,
        turkish_chars_output,
        turkish_chars_preserved,
        turkish_char_mismatches,
        source_paragraphs: src_stats.paragraphs,
        output_paragraphs: out_stats.paragraphs,
        source_page_breaks: source_breaks.len(),
        output_page_breaks: output_breaks.len(),
        source_tables: src_stats.tables,
        output_tables: out_stats.tables,
        source_table_rows: src_stats.table_rows,
        output_table_rows: out_stats.table_rows,
        source_table_cells: src_stats.table_cells,
        output_table_cells: out_stats.table_cells,
        source_merged_cells: src_stats.merged_cells,
        output_merged_cells: out_stats.merged_cells,
        vertical_merges_split: tables.split_merges > 0,
        source_table_border_edges,
        output_table_border_edges,
        table_borders_preserved,
        source_images,
        output_images: out_stats.images,
        source_hyperlinks: source_links.len(),
        output_hyperlinks: output_links.len(),
        hyperlinks_preserved,
        margins_preserved,
        dimensions_preserved,
        orientation_preserved,
        potential_overflow_detected,
    }
}

/// What the output must contain, given that UYAP shows one header and one footer.
struct Expected<'a> {
    source: &'a Document,
    /// Header of the first page that the writer placed at the top of the body.
    leading: Option<&'a HeaderFooterSection>,
    /// Headers and footers with content, without repetitions.
    bands: Vec<&'a HeaderFooterSection>,
}

impl<'a> Expected<'a> {
    fn new(source: &'a Document, output: &Document) -> Self {
        let mut bands: Vec<&HeaderFooterSection> = Vec::new();
        for section in source.headers.iter().chain(&source.footers) {
            let empty = blocks_text(&section.blocks, Some("1")).trim().is_empty()
                && count_images(&section.blocks) == 0
                && top_tables(&section.blocks).is_empty();
            if !empty
                && !bands
                    .iter()
                    .any(|b| b.kind == section.kind && b.blocks == section.blocks)
            {
                bands.push(section);
            }
        }
        let body = words(&blocks_text(&source.body, None));
        let out_body = words(&blocks_text(&output.body, None));
        let mut expected = Self {
            source,
            leading: None,
            bands,
        };
        let output_images = count_images(&output.body);
        let moved = expected.bands.iter().position(|section| {
            let text = words(&blocks_text(&section.blocks, Some("1")));
            let images = count_images(&section.blocks);
            (!text.is_empty() || images > 0)
                && join_words(&text, &body) == out_body
                && images + count_images(&source.body) == output_images
        });
        if let Some(index) = moved
            && (body != out_body || output_images != count_images(&source.body))
        {
            expected.leading = Some(expected.bands.remove(index));
        }
        expected
    }

    fn leading_blocks(&self) -> &'a [Block] {
        self.leading
            .map_or(&[], |section| section.blocks.as_slice())
    }

    fn body_text(&self) -> String {
        join_words(
            &words(&blocks_text(self.leading_blocks(), Some("1"))),
            &words(&blocks_text(&self.source.body, None)),
        )
    }

    fn band_words(&self) -> Vec<String> {
        self.bands
            .iter()
            .flat_map(|section| content_words(&section.blocks))
            .collect()
    }

    fn compare_tables(&self, output: &Document) -> TableComparison {
        let mut result = TableComparison::default();
        let mut body = top_tables(self.leading_blocks());
        body.extend(top_tables(&self.source.body));
        result.compare_all(&body, &top_tables(&output.body));

        let bands: Vec<&Table> = self
            .bands
            .iter()
            .flat_map(|section| top_tables(&section.blocks))
            .collect();
        let out_bands: Vec<&Table> = output
            .headers
            .iter()
            .chain(&output.footers)
            .flat_map(|section| top_tables(&section.blocks))
            .collect();
        result.compare_all(&bands, &out_bands);
        result
    }

    fn images(&self) -> Vec<&'a str> {
        let mut ids = Vec::new();
        for section in &self.bands {
            if section.kind == udfora_document::HeaderFooterKind::Header {
                collect_images(&section.blocks, &mut ids);
            }
        }
        collect_images(self.leading_blocks(), &mut ids);
        collect_images(&self.source.body, &mut ids);
        for section in &self.bands {
            if section.kind == udfora_document::HeaderFooterKind::Footer {
                collect_images(&section.blocks, &mut ids);
            }
        }
        ids
    }

    fn image_count(&self) -> usize {
        self.images().len()
    }

    fn images_match(&self, output: &Document) -> bool {
        let mut out_ids = Vec::new();
        for section in &output.headers {
            collect_images(&section.blocks, &mut out_ids);
        }
        collect_images(&output.body, &mut out_ids);
        for section in &output.footers {
            collect_images(&section.blocks, &mut out_ids);
        }
        let ids = self.images();
        let bytes = |doc: &'a Document, id: &str| doc.find_resource(id).map(|r| r.bytes.as_slice());
        ids.len() == out_ids.len()
            && ids.iter().zip(&out_ids).all(|(src, out)| {
                bytes(self.source, src).is_some_and(|b| {
                    output
                        .find_resource(out)
                        .is_some_and(|resource| resource.bytes == b)
                })
            })
    }

    /// Every web or e-mail link must keep its address and its text.
    fn links_match(&self, output_links: &[(String, String)]) -> bool {
        let mut wanted: BTreeMap<String, String> = BTreeMap::new();
        let leading = self.leading.into_iter().chain(self.bands.iter().copied());
        let mut source_links = Vec::new();
        for section in leading {
            collect_links(&section.blocks, &mut source_links);
        }
        collect_links(&self.source.body, &mut source_links);
        for link in source_links {
            let (target, text) = link_text(link);
            if let Some(url) = uyap_link_url(&target)
                && !text.is_empty()
            {
                add_sorted(&mut wanted, url, &text);
            }
        }
        let mut found: BTreeMap<String, String> = BTreeMap::new();
        for (target, text) in output_links {
            add_sorted(&mut found, target.clone(), text);
        }
        wanted == found
    }
}

/// Collects the characters of all links to one address, independent of how links were split.
fn add_sorted(map: &mut BTreeMap<String, String>, target: String, text: &str) {
    let entry = map.entry(target).or_default();
    let mut chars: Vec<char> = entry.chars().chain(text.chars()).collect();
    chars.sort_unstable();
    *entry = chars.into_iter().collect();
}

fn link_text(link: &Hyperlink) -> (String, String) {
    let text: String = link.runs.iter().map(|run| run.text.as_str()).collect();
    let text = to_uyap_text(&text).text;
    (
        link.target.clone(),
        text.chars().filter(|c| !c.is_whitespace()).collect(),
    )
}

fn links(doc: &Document) -> Vec<(String, String)> {
    let mut found = Vec::new();
    for section in doc.headers.iter().chain(&doc.footers) {
        collect_links(&section.blocks, &mut found);
    }
    collect_links(&doc.body, &mut found);
    found
        .into_iter()
        .map(link_text)
        .filter(|(target, text)| uyap_link_url(target).is_some() && !text.is_empty())
        .collect()
}

fn collect_links<'a>(blocks: &'a [Block], out: &mut Vec<&'a Hyperlink>) {
    for block in blocks {
        match block {
            Block::Paragraph(p) => out.extend(p.inlines.iter().filter_map(|i| match i {
                Inline::Hyperlink(link) => Some(link),
                _ => None,
            })),
            Block::Table(t) => {
                for cell in t.rows.iter().flat_map(|r| &r.cells) {
                    collect_links(&cell.blocks, out);
                }
            }
            _ => {}
        }
    }
}

fn visual_page_layout_matches(source: &[Block], output: &[Block]) -> bool {
    // Counting PNGs and comparing bytes alone misses a lost SpaceAbove. That would move
    // a footer into the middle of the page while keeping every pixel and page break.
    source.len() == output.len()
        && source.iter().zip(output).all(|(a, b)| match (a, b) {
            (Block::PageBreak, Block::PageBreak) => true,
            (Block::Paragraph(a), Block::Paragraph(b)) => {
                let ([Inline::Image(left)], [Inline::Image(right)]) =
                    (a.inlines.as_slice(), b.inlines.as_slice())
                else {
                    return false;
                };
                let same = |x: f64, y: f64| (x - y).abs() < 0.01;
                same(left.width_pt, right.width_pt)
                    && same(left.height_pt, right.height_pt)
                    && a.style.alignment == b.style.alignment
                    && same(
                        a.style.space_before_pt.unwrap_or(0.0),
                        b.style.space_before_pt.unwrap_or(0.0),
                    )
                    && same(
                        a.style.space_after_pt.unwrap_or(0.0),
                        b.style.space_after_pt.unwrap_or(0.0),
                    )
            }
            _ => false,
        })
}

fn collect_images<'a>(blocks: &'a [Block], out: &mut Vec<&'a str>) {
    for block in blocks {
        match block {
            Block::Paragraph(p) => out.extend(p.inlines.iter().filter_map(|i| match i {
                Inline::Image(image) => Some(image.resource_id.as_str()),
                _ => None,
            })),
            Block::Table(t) => {
                for cell in t.rows.iter().flat_map(|r| &r.cells) {
                    collect_images(&cell.blocks, out);
                }
            }
            _ => {}
        }
    }
}

fn count_images(blocks: &[Block]) -> usize {
    let mut ids = Vec::new();
    collect_images(blocks, &mut ids);
    ids.len()
}

/// Global text and image order are checked separately. Compare the amount of each
/// before every manual break as well, including breaks preceding a paragraph.
fn page_boundaries(body: &[Block], leading: &[Block]) -> Vec<(usize, usize)> {
    let mut breaks = Vec::new();
    let mut first = 0;
    let mut characters = 0;
    let mut images = 0;
    for (index, block) in body.iter().enumerate() {
        let before = matches!(block, Block::Paragraph(p) if p.style.page_break_before);
        if !before && !matches!(block, Block::PageBreak | Block::SectionBreak(_)) {
            continue;
        }
        let prefix = &body[first..index];
        let mut text = String::new();
        if breaks.is_empty() {
            push_blocks_text(leading, Some("1"), &mut text);
            images += count_images(leading);
        }
        push_blocks_text(prefix, None, &mut text);
        characters += words(&text).split_whitespace().map(str::len).sum::<usize>();
        images += count_images(prefix);
        breaks.push((characters, images));
        first = index + usize::from(!before);
    }
    breaks
}

/// Text of the blocks the way it must appear in UYAP. Page number fields carry no text of their
/// own; `page` replaces them where the page is known.
fn blocks_text(blocks: &[Block], page: Option<&str>) -> String {
    let mut out = String::new();
    push_blocks_text(blocks, page, &mut out);
    out
}

fn push_blocks_text(blocks: &[Block], page: Option<&str>, out: &mut String) {
    for block in blocks {
        match block {
            Block::Paragraph(p) => {
                for inline in &p.inlines {
                    match inline {
                        Inline::TextRun(run) => out.push_str(&run.text),
                        Inline::Tab => out.push('\t'),
                        Inline::LineBreak => out.push('\n'),
                        Inline::Hyperlink(link) => {
                            link.runs.iter().for_each(|run| out.push_str(&run.text));
                        }
                        Inline::Field(field) => {
                            let known = page.filter(|_| is_page_number_field(field));
                            out.push_str(known.unwrap_or(&field.display_text));
                        }
                        Inline::Unsupported(u) => {
                            out.push_str(u.fallback_text.as_deref().unwrap_or_default());
                        }
                        Inline::Image(_) => {}
                    }
                }
            }
            Block::Table(t) => {
                for cell in t.rows.iter().flat_map(|r| &r.cells) {
                    push_blocks_text(&cell.blocks, page, out);
                }
            }
            Block::Unsupported(u) => out.push_str(u.fallback_text.as_deref().unwrap_or_default()),
            Block::PageBreak | Block::SectionBreak(_) => {}
        }
        out.push('\n');
    }
}

/// Words of a header or footer. The page number and the page count are attributes in UYAP, so
/// they and the punctuation around them do not count as text.
fn content_words(blocks: &[Block]) -> Vec<String> {
    alphanumeric_words(&blocks_text(&without_page_numbers(blocks), None))
}

fn has_page_number(blocks: &[Block]) -> bool {
    blocks.iter().any(|block| match block {
        Block::Paragraph(p) => p
            .inlines
            .iter()
            .any(|i| matches!(i, Inline::Field(f) if is_page_number_field(f))),
        Block::Table(t) => t
            .rows
            .iter()
            .flat_map(|r| &r.cells)
            .any(|cell| has_page_number(&cell.blocks)),
        _ => false,
    })
}

fn retain_inlines(blocks: &mut [Block], keep: &dyn Fn(&Inline) -> bool) {
    for block in blocks {
        match block {
            Block::Paragraph(p) => p.inlines.retain(|inline| keep(inline)),
            Block::Table(t) => {
                for cell in t.rows.iter_mut().flat_map(|r| &mut r.cells) {
                    retain_inlines(&mut cell.blocks, keep);
                }
            }
            _ => {}
        }
    }
}

fn alphanumeric_words(text: &str) -> Vec<String> {
    words(text)
        .split_whitespace()
        .filter(|word| word.chars().any(char::is_alphanumeric))
        .map(str::to_string)
        .collect()
}

fn output_band_words(output: &Document) -> Vec<String> {
    output
        .headers
        .iter()
        .chain(&output.footers)
        .flat_map(|section| content_words(&section.blocks))
        .collect()
}

/// Page counts of the source: they may stay in a header or footer as fixed text.
fn band_totals(source: &Document) -> Vec<String> {
    let mut totals = Vec::new();
    for section in source.headers.iter().chain(&source.footers) {
        let mut blocks = section.blocks.clone();
        retain_inlines(
            &mut blocks,
            &|inline| matches!(inline, Inline::Field(f) if is_page_total_field(f)),
        );
        totals.extend(alphanumeric_words(&blocks_text(&blocks, None)));
    }
    totals
}

struct BandComparison {
    found: usize,
    exact: bool,
}

/// Headers and footers are compared as a set of words: joining variants and moving the page number
/// changes their order, but every word has to be there and nothing may be added.
fn compare_band_words(src: &[String], out: &[String], totals: &[String]) -> BandComparison {
    let mut counts: BTreeMap<&str, isize> = BTreeMap::new();
    for word in out {
        *counts.entry(word).or_default() += 1;
    }
    let mut found = 0;
    for word in src {
        let count = counts.entry(word).or_default();
        found += usize::from(*count > 0);
        *count -= 1;
    }
    for word in totals {
        if let Some(count) = counts.get_mut(word.as_str())
            && *count > 0
        {
            *count -= 1;
        }
    }
    BandComparison {
        found,
        exact: counts.values().all(|&count| count == 0),
    }
}

fn top_tables(blocks: &[Block]) -> Vec<&Table> {
    blocks
        .iter()
        .filter_map(|block| match block {
            Block::Table(t) => Some(t),
            _ => None,
        })
        .collect()
}

#[derive(Debug, Default)]
struct TableComparison {
    mismatches: usize,
    split_merges: usize,
    expected_edges: usize,
    found_edges: usize,
}

impl TableComparison {
    fn compare_all(&mut self, src: &[&Table], out: &[&Table]) {
        self.mismatches += src.len().abs_diff(out.len());
        for (src, out) in src.iter().zip(out) {
            self.compare(src, out);
        }
    }

    /// Every source cell must stand at its grid position with its content. A vertically merged
    /// cell must continue as empty cells without a line between them, and every further output
    /// cell must be an empty filler.
    fn compare(&mut self, src: &Table, out: &Table) {
        if src.rows.len() != out.rows.len() || src.column_count != out.column_count {
            self.mismatches += 1;
            return;
        }
        self.mismatches += src
            .rows
            .iter()
            .zip(&out.rows)
            .filter(|(left, right)| left.is_header != right.is_header)
            .count();
        let mut claimed: Vec<Vec<bool>> = out
            .rows
            .iter()
            .map(|r| vec![false; r.cells.len()])
            .collect();
        for cell in src.rows.iter().flat_map(|r| &r.cells) {
            let borders = cell.borders.effective_with_fallback(&src.default_borders);
            self.split_merges += usize::from(cell.row_span > 1);
            for row in cell.grid_row..cell.grid_row + cell.row_span {
                let starts = row == cell.grid_row;
                let ends = row + 1 == cell.grid_row + cell.row_span;
                self.expected_edges += visible_edges(&borders, starts, ends);
                let found = out.rows.get(row).and_then(|r| {
                    r.cells
                        .iter()
                        .position(|c| c.grid_col == cell.grid_col && c.col_span == cell.col_span)
                });
                let Some(index) = found else {
                    self.mismatches += 1;
                    continue;
                };
                claimed[row][index] = true;
                let piece = &out.rows[row].cells[index];
                let drawn = piece.borders.effective_with_fallback(&out.default_borders);
                self.found_edges += shared_edges(&borders, &drawn, starts, ends);
                let inner_line = (!starts && drawn.top.is_some_and(|e| e.is_visible()))
                    || (!ends && drawn.bottom.is_some_and(|e| e.is_visible()));
                self.mismatches += usize::from(inner_line);
                if starts {
                    self.compare_content(cell, piece);
                } else {
                    self.mismatches += usize::from(!is_empty_cell(piece));
                }
            }
        }
        for (row, claimed) in out.rows.iter().zip(&claimed) {
            for (cell, claimed) in row.cells.iter().zip(claimed) {
                self.mismatches += usize::from(!claimed && !is_empty_cell(cell));
            }
        }
    }

    fn compare_content(&mut self, src: &TableCell, out: &TableCell) {
        let same_text = if has_page_number(&src.blocks) {
            // The page number leaves the cell together with the words in front of it. That they
            // are still in the header or footer is checked with all its other words.
            let kept = content_words(&src.blocks);
            content_words(&out.blocks).iter().all(|w| kept.contains(w))
        } else {
            words(&blocks_text(&src.blocks, None)) == words(&blocks_text(&out.blocks, None))
        };
        let same_images = count_images(&src.blocks) == count_images(&out.blocks);
        self.mismatches += usize::from(!same_text || !same_images);
        self.compare_all(&top_tables(&src.blocks), &top_tables(&out.blocks));
    }
}

fn is_empty_cell(cell: &TableCell) -> bool {
    blocks_text(&cell.blocks, None).trim().is_empty()
        && count_images(&cell.blocks) == 0
        && top_tables(&cell.blocks).is_empty()
}

fn edge_flags(borders: &CellBorders, starts: bool, ends: bool) -> [bool; 4] {
    let visible = |edge: Option<udfora_document::BorderEdge>| edge.is_some_and(|e| e.is_visible());
    [
        starts && visible(borders.top),
        visible(borders.right),
        ends && visible(borders.bottom),
        visible(borders.left),
    ]
}

fn visible_edges(borders: &CellBorders, starts: bool, ends: bool) -> usize {
    let flags = edge_flags(borders, starts, ends);
    flags.into_iter().filter(|flag| *flag).count()
}

fn shared_edges(src: &CellBorders, out: &CellBorders, starts: bool, ends: bool) -> usize {
    edge_flags(src, starts, ends)
        .into_iter()
        .zip(edge_flags(out, starts, ends))
        .filter(|(src, out)| *src && *out)
        .count()
}

/// Text as single-spaced words, with everything UYAP cannot store already written out.
fn words(text: &str) -> String {
    let clean = to_uyap_text(text).text;
    let nfc: String = clean.nfc().collect();
    nfc.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn join_words(a: &str, b: &str) -> String {
    match (a.is_empty(), b.is_empty()) {
        (true, _) => b.to_string(),
        (_, true) => a.to_string(),
        _ => format!("{a} {b}"),
    }
}

/// Computes an order-sensitive word preservation ratio and whether token order was preserved.
/// Prevents scrambled, duplicated, or silently reordered paragraphs from scoring 100%.
fn compute_ordered_text_preservation(src: &str, out: &str) -> (f64, bool) {
    if src.is_empty() {
        return (1.0, out.is_empty());
    }
    if src == out {
        return (1.0, true);
    }

    let src_tokens: Vec<&str> = src.split(' ').collect();
    let out_tokens: Vec<&str> = out.split(' ').collect();

    if src_tokens.len().saturating_mul(out_tokens.len()) <= 500_000 {
        // Exact DP Longest Common Subsequence length on words.
        let m = out_tokens.len();
        let mut prev = vec![0usize; m + 1];
        let mut curr = vec![0usize; m + 1];
        for s_tok in &src_tokens {
            for (j, o_tok) in out_tokens.iter().enumerate() {
                curr[j + 1] = if s_tok == o_tok {
                    prev[j] + 1
                } else {
                    prev[j + 1].max(curr[j])
                };
            }
            std::mem::swap(&mut prev, &mut curr);
            curr.fill(0);
        }
        let lcs = prev[m];
        let denom = src_tokens.len().max(out_tokens.len()).max(1);
        let ratio = (lcs as f64) / (denom as f64);
        let order_ok = lcs == src_tokens.len() && out_tokens.len() == src_tokens.len();
        (ratio, order_ok)
    } else {
        // Fast bounded-lookahead ordered match for very large documents.
        let mut j = 0usize;
        let mut matched = 0usize;
        for s_tok in &src_tokens {
            let end = (j + 128).min(out_tokens.len());
            if let Some(rel) = out_tokens[j..end].iter().position(|t| t == s_tok) {
                matched += 1;
                j += rel + 1;
            }
        }
        let denom = src_tokens.len().max(out_tokens.len()).max(1);
        let ratio = (matched as f64) / (denom as f64);
        (
            ratio,
            matched == src_tokens.len() && out_tokens.len() == src_tokens.len(),
        )
    }
}

fn turkish_char_histogram(body: &str, bands: &[String]) -> BTreeMap<char, usize> {
    let mut map = BTreeMap::new();
    for ch in body.chars().chain(bands.iter().flat_map(|w| w.chars())) {
        if TURKISH_DIACRITICS.contains(&ch) {
            *map.entry(ch).or_default() += 1;
        }
    }
    map
}

fn has_image_overflow(doc: &Document) -> bool {
    let pw = doc.page_layout.printable_width_pt();
    let ph = doc.page_layout.printable_height_pt();
    blocks_have_image_overflow(&doc.body, pw, ph)
        || doc
            .headers
            .iter()
            .any(|h| blocks_have_image_overflow(&h.blocks, pw, ph))
        || doc
            .footers
            .iter()
            .any(|f| blocks_have_image_overflow(&f.blocks, pw, ph))
}

fn blocks_have_image_overflow(blocks: &[Block], pw: f64, ph: f64) -> bool {
    for block in blocks {
        match block {
            Block::Paragraph(p) => {
                for inline in &p.inlines {
                    if let Inline::Image(img) = inline
                        && (img.width_pt > pw + 1.0 || img.height_pt > ph + 1.0)
                    {
                        return true;
                    }
                }
            }
            Block::Table(t) => {
                for row in &t.rows {
                    for cell in &row.cells {
                        if blocks_have_image_overflow(&cell.blocks, pw, ph) {
                            return true;
                        }
                    }
                }
            }
            _ => {}
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use udfora_document::{BorderEdge, Color, Paragraph, TableRow};

    #[test]
    fn ordered_comparison_detects_reordered_text() {
        let mut src = Document::default();
        src.body.push(Block::Paragraph(Paragraph::from_text(
            "Davacı davalı borçlu",
        )));
        let mut out = Document::default();
        out.body.push(Block::Paragraph(Paragraph::from_text(
            "borçlu davalı Davacı",
        )));

        let mut diags = DiagnosticCollector::new(32);
        let report = compare_document_fidelity(&src, &out, &mut diags);
        assert!(!report.text_order_preserved);
        assert!(!report.acceptable);
        assert!(report.text_preservation_ratio < 0.9);
    }

    #[test]
    fn per_char_turkish_histogram_catches_swaps() {
        let mut src = Document::default();
        src.body
            .push(Block::Paragraph(Paragraph::from_text("çağrı şube")));
        let mut out = Document::default();
        out.body
            .push(Block::Paragraph(Paragraph::from_text("cagrı sube")));

        let mut diags = DiagnosticCollector::new(32);
        let report = compare_document_fidelity(&src, &out, &mut diags);
        assert!(!report.turkish_chars_preserved);
        assert!(!report.turkish_char_mismatches.is_empty());
        assert!(!report.acceptable);
    }

    #[test]
    fn border_edge_count_catches_single_missing_side() {
        let full_border = CellBorders::all(BorderEdge::single(0.75, Color::BLACK));
        let three_sides = CellBorders {
            left: None,
            ..full_border
        };

        let make_doc = |borders| {
            let mut doc = Document::default();
            let mut cell = TableCell::new(0, 0, vec![Block::Paragraph(Paragraph::from_text("A"))]);
            cell.borders = borders;
            doc.body.push(Block::Table(Table {
                name: Some("T".to_string()),
                column_count: 1,
                column_widths: vec![],
                default_borders: CellBorders::default(),
                default_padding: Default::default(),
                rows: vec![TableRow {
                    name: None,
                    is_header: false,
                    height_pt: None,
                    cells: vec![cell],
                }],
            }));
            doc
        };

        let src = make_doc(full_border);
        let out = make_doc(three_sides);
        let mut diags = DiagnosticCollector::new(32);
        let report = compare_document_fidelity(&src, &out, &mut diags);
        assert_eq!(report.source_table_border_edges, 4);
        assert_eq!(report.output_table_border_edges, 3);
        assert!(!report.table_borders_preserved);
        assert!(!report.acceptable);
    }
}
