//! An Office print can extract the right Unicode text while painting a missing glyph.
use super::{ContentBudget, PageInterpreter, parse_pdf_for_source};
use crate::print_check::{PrintCheck, SpreadsheetPrintCheck};
use crate::{ConversionOptions, ConvertError};
use lopdf::{Document, Stream, dictionary};
use udfora_core::{ConversionMode, DiagnosticCollector};

fn printout(text: &[u8]) -> Vec<u8> {
    let mut pdf = Document::with_version("1.5");
    let pages = pdf.new_object_id();
    let cmap = pdf.add_object(Stream::new(
        dictionary! {},
        b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap
/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def
/CMapName /Adobe-Identity-UCS def /CMapType 2 def
1 begincodespacerange <00> <FF> endcodespacerange
2 beginbfchar <00> <D83DDCCB> <01> <0041> endbfchar
endcmap CMapName currentdict /CMap defineresource pop end end"
            .to_vec(),
    ));
    let font = pdf.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "TrueType", "BaseFont" => "AAAAAA+Synthetic",
        "FirstChar" => 0, "LastChar" => 1, "Widths" => vec![750.into(), 666.into()],
        "ToUnicode" => cmap,
    });
    let content = pdf.add_object(Stream::new(dictionary! {}, text.to_vec()));
    let id = pdf.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages, "Contents" => content,
        "MediaBox" => vec![0.into(),0.into(),144.into(),144.into()],
        "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
    });
    pdf.objects.insert(
        pages,
        dictionary! {
            "Type" => "Pages", "Kids" => vec![id.into()], "Count" => 1,
        }
        .into(),
    );
    let root = pdf.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    pdf.trailer.set("Root", root);
    let mut bytes = Vec::new();
    pdf.save_to(&mut bytes).unwrap();
    bytes
}

#[test]
fn office_must_not_approve_a_missing_glyph_based_on_to_unicode() {
    let bad = printout(b"BT /F1 11 Tf 12 96 Td [<01> 1 <00>] TJ ET");
    let pdf = Document::load_mem(&bad).unwrap();
    let page =
        PageInterpreter::scan(&pdf, 1, pdf.get_pages()[&1], &mut ContentBudget::new()).unwrap();
    assert!(page.lines.concat().contains('📋'));
    let options = ConversionOptions {
        mode: ConversionMode::VisualPreservation,
        ..Default::default()
    };
    let render = |data: &[u8], check| {
        parse_pdf_for_source(data, check, &options, &mut DiagnosticCollector::new(0))
    };
    let office = || {
        Some(PrintCheck::Office {
            require_images: false,
        })
    };
    for check in [
        office(),
        Some(PrintCheck::Spreadsheet(SpreadsheetPrintCheck::default())),
    ] {
        assert!(
            matches!(render(&bad, check), Err(ConvertError::ValidationFailed(code)) if code == "office.print_glyph_unverified")
        );
    }
    // The reserved entry being in the map is harmless until the page actually uses it.
    let good = printout(b"BT /F1 11 Tf 12 96 Td <01> Tj ET");
    render(&good, office()).unwrap();
    // An original PDF defines its own appearance. The Office subset convention does not apply.
    render(&bad, None).unwrap();
}
