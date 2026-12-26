use std::io::{Cursor, Write};
use std::process::Command;

use zip::write::SimpleFileOptions;

fn udfora_bin() -> &'static str {
    env!("CARGO_BIN_EXE_udfora")
}

fn minimal_docx() -> Vec<u8> {
    let doc_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:r><w:t>CLI E2E Sentetik Test — çğıİöşü</w:t></w:r></w:p>
    <w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="850" w:right="850" w:bottom="850" w:left="850"/></w:sectPr>
  </w:body>
</w:document>"#;
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zw = zip::ZipWriter::new(&mut cursor);
        let opts =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        zw.start_file("word/document.xml", opts).unwrap();
        zw.write_all(doc_xml.as_bytes()).unwrap();
        zw.finish().unwrap();
    }
    cursor.into_inner()
}

#[test]
fn cli_convert_validate_inspect_and_overwrite_safety_work_end_to_end() {
    let dir = tempfile::tempdir().unwrap();
    let docx_path = dir.path().join("petition.docx");
    let udf_path = dir.path().join("petition.udf");
    std::fs::write(&docx_path, minimal_docx()).unwrap();

    // --version
    let ver = Command::new(udfora_bin())
        .arg("--version")
        .output()
        .unwrap();
    assert!(ver.status.success());
    assert!(String::from_utf8_lossy(&ver.stdout).contains("udfora"));

    // convert (defaults to source directory)
    let conv = Command::new(udfora_bin())
        .args(["convert", docx_path.to_str().unwrap(), "--lang", "tr"])
        .output()
        .unwrap();
    assert!(
        conv.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&conv.stderr)
    );
    assert!(udf_path.exists());

    // second convert without --force must exit with code 4 (output exists)
    let overwrite_refused = Command::new(udfora_bin())
        .args(["convert", docx_path.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(overwrite_refused.status.code(), Some(4));

    // validate --json
    let val = Command::new(udfora_bin())
        .args(["validate", udf_path.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    assert!(val.status.success());
    let val_json: serde_json::Value = serde_json::from_slice(&val.stdout).unwrap();
    assert_eq!(val_json["structural"]["valid"], true);
    assert_eq!(val_json["visual"]["outcome"]["status"], "unavailable");

    // inspect --json
    let insp = Command::new(udfora_bin())
        .args(["inspect", udf_path.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    assert!(insp.status.success());
    let insp_json: serde_json::Value = serde_json::from_slice(&insp.stdout).unwrap();
    assert_eq!(insp_json["format_id"], "1.8");
    assert_eq!(insp_json["has_content_xml"], true);

    // invalid file must fail validate with exit code 3
    let bad_path = dir.path().join("corrupt.udf");
    std::fs::write(&bad_path, b"not a zip").unwrap();
    let bad_val = Command::new(udfora_bin())
        .args(["validate", bad_path.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(bad_val.status.code(), Some(3));

    // --colophon easter egg must remain completely removed (clap exit code 2)
    let colophon = Command::new(udfora_bin())
        .arg("--colophon")
        .output()
        .unwrap();
    assert_eq!(colophon.status.code(), Some(2));

    // missing subcommand must exit with code 2
    let no_cmd = Command::new(udfora_bin()).output().unwrap();
    assert_eq!(no_cmd.status.code(), Some(2));

    // fail-closed conversion refuses to write output for missing embedded image (exit code 3)
    let broken_docx_path = dir.path().join("broken_img.docx");
    let broken_udf_path = dir.path().join("broken_img.udf");
    let broken_bytes = {
        let doc_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture">
  <w:body><w:p><w:r><w:t>Broken image doc</w:t></w:r><w:r><w:drawing><wp:inline><wp:extent cx="635000" cy="635000"/><a:graphic><a:graphicData><pic:pic><pic:blipFill><a:blip r:embed="rMissing"/></pic:blipFill></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p></w:body>
</w:document>"#;
        let rels_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rMissing" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/missing.png"/>
</Relationships>"#;
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut zw = zip::ZipWriter::new(&mut cursor);
            let opts =
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            zw.start_file("word/document.xml", opts).unwrap();
            zw.write_all(doc_xml.as_bytes()).unwrap();
            zw.start_file("word/_rels/document.xml.rels", opts).unwrap();
            zw.write_all(rels_xml.as_bytes()).unwrap();
            zw.finish().unwrap();
        }
        cursor.into_inner()
    };
    std::fs::write(&broken_docx_path, broken_bytes).unwrap();
    let fail_closed = Command::new(udfora_bin())
        .args(["convert", broken_docx_path.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(fail_closed.status.code(), Some(3));
    assert!(!broken_udf_path.exists());

    // inspect redacts documentproperties.xml values unless --show-xml is passed
    let prop_udf_path = dir.path().join("with_props.udf");
    let prop_bytes = {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?><template format_id="1.8"><content><![CDATA[Test
]]></content><properties><pageFormat mediaSizeName="1" leftMargin="42.5" rightMargin="42.5" topMargin="42.5" bottomMargin="42.5" paperOrientation="1" headerFOffset="20.0" footerFOffset="20.0"/></properties><elements resolver="hvl-default"><paragraph><content startOffset="0" length="5"/></paragraph></elements><styles><style name="hvl-default" family="Times New Roman" size="12"/></styles></template>"#;
        let props = r#"<?xml version="1.0" encoding="UTF-8"?><properties><entry key="author">SECRET_NAME_123</entry></properties>"#;
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut zw = zip::ZipWriter::new(&mut cursor);
            let opts =
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            zw.start_file("content.xml", opts).unwrap();
            zw.write_all(xml.as_bytes()).unwrap();
            zw.start_file("documentproperties.xml", opts).unwrap();
            zw.write_all(props.as_bytes()).unwrap();
            zw.finish().unwrap();
        }
        cursor.into_inner()
    };
    std::fs::write(&prop_udf_path, prop_bytes).unwrap();
    let insp_redacted = Command::new(udfora_bin())
        .args(["inspect", prop_udf_path.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    assert!(insp_redacted.status.success());
    assert!(!String::from_utf8_lossy(&insp_redacted.stdout).contains("SECRET_NAME_123"));
}
