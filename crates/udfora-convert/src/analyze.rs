use udfora_core::{Diagnostic, DiagnosticCategory, DiagnosticCollector, DiagnosticSeverity};
use udfora_document::{Block, Document, Inline, Table};

/// Performs layout and UYAP compatibility analysis on the intermediate document model
/// prior to UDF serialization, surfacing potential layout or representation limits explicitly.
pub fn analyze_layout_and_compatibility(doc: &Document, diagnostics: &mut DiagnosticCollector) {
    let stats = doc.stats();
    if stats.paragraphs == 0 && stats.tables == 0 && stats.images == 0 {
        diagnostics.push(Diagnostic::new(
            "analyze.empty_document",
            DiagnosticSeverity::Warning,
            DiagnosticCategory::Fidelity,
            "document",
            "Source document contains no visible paragraphs, tables, or images.",
            "Kaynak belge görünür paragraf, tablo veya görsel içermiyor.",
        ));
    }

    if doc.page_layout.printable_width_pt() < 72.0 || doc.page_layout.printable_height_pt() < 72.0 {
        diagnostics.push(Diagnostic::new(
            "analyze.narrow_printable_area",
            DiagnosticSeverity::Warning,
            DiagnosticCategory::Fidelity,
            "properties.pageFormat",
            "Configured page margins leave less than 1 inch (72 pt) of printable space.",
            "Yapılandırılan sayfa kenar boşlukları 1 inçten (72 pt) az yazdırılabilir alan bırakıyor.",
        ));
    }

    let printable_w = doc.page_layout.printable_width_pt();
    let printable_h = doc.page_layout.printable_height_pt();
    inspect_blocks(&doc.body, "body", printable_w, printable_h, diagnostics);
}

fn inspect_blocks(
    blocks: &[Block],
    loc: &str,
    printable_w: f64,
    printable_h: f64,
    diagnostics: &mut DiagnosticCollector,
) {
    for (idx, block) in blocks.iter().enumerate() {
        let bloc = format!("{loc}[{idx}]");
        match block {
            Block::Paragraph(p) => {
                for (ii, inline) in p.inlines.iter().enumerate() {
                    if let Inline::Image(img) = inline
                        && (img.width_pt > printable_w || img.height_pt > printable_h)
                    {
                        diagnostics.push(Diagnostic::new(
                                "analyze.image_requires_scaling",
                                DiagnosticSeverity::Info,
                                DiagnosticCategory::Fidelity,
                                format!("{bloc}.inlines[{ii}]"),
                                format!(
                                    "Source image ({:.1}x{:.1} pt) exceeds printable page bounds ({:.1}x{:.1} pt) and will be scaled proportionally.",
                                    img.width_pt, img.height_pt, printable_w, printable_h
                                ),
                                format!(
                                    "Kaynak görsel ({:.1}x{:.1} pt) yazdırılabilir sayfa sınırlarını ({:.1}x{:.1} pt) aşıyor; orantılı ölçeklenecek.",
                                    img.width_pt, img.height_pt, printable_w, printable_h
                                ),
                            ));
                    }
                }
            }
            Block::Table(table) => {
                inspect_table(table, &bloc, printable_w, printable_h, diagnostics);
            }
            _ => {}
        }
    }
}

fn inspect_table(
    table: &Table,
    loc: &str,
    printable_w: f64,
    printable_h: f64,
    diagnostics: &mut DiagnosticCollector,
) {
    if table.rows.len() > 40 {
        diagnostics.push(Diagnostic::new(
            "analyze.multipage_table",
            DiagnosticSeverity::Info,
            DiagnosticCategory::Compatibility,
            loc.to_string(),
            format!(
                "Table has {} rows and likely spans multiple pages; verify page-break row splitting in official UYAP Editor.",
                table.rows.len()
            ),
            format!(
                "Tablo {} satır içeriyor ve büyük olasılıkla birden fazla sayfaya yayılıyor; resmi UYAP Editör'de sayfa bölünmesini kontrol edin.",
                table.rows.len()
            ),
        ));
    }

    for (ri, row) in table.rows.iter().enumerate() {
        for (ci, cell) in row.cells.iter().enumerate() {
            inspect_blocks(
                &cell.blocks,
                &format!("{loc}.rows[{ri}].cells[{ci}]"),
                printable_w,
                printable_h,
                diagnostics,
            );
        }
    }
}
