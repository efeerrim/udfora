mod common;

use udfora_convert::{ConversionOptions, convert_bytes, convert_file};
use udfora_core::{CoreError, OverwritePolicy, SecurityLimits, detect_format_from_bytes};
use udfora_udf::{UdfWriteOptions, read_udf_bytes, write_udf_bytes};
use udfora_validate::validate_udf_bytes;

#[test]
fn rejects_xxe_dtd_attack_in_both_docx_and_udf() {
    let xxe_docx_body = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE foo [<!ENTITY xxe SYSTEM "file:///etc/passwd">]>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body><w:p><w:r><w:t>&xxe;</w:t></w:r></w:p></w:body>
</w:document>"#;
    let malicious_docx = common::build_zip(&[("word/document.xml", xxe_docx_body.as_bytes())]);
    assert!(convert_bytes(&malicious_docx, &ConversionOptions::default()).is_err());

    let xxe_udf_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE template [<!ENTITY secret SYSTEM "file:///etc/passwd">]>
<template format_id="1.8"><content><![CDATA[&secret;]]></content><elements/></template>"#;
    let malicious_udf = common::build_zip(&[("content.xml", xxe_udf_xml.as_bytes())]);
    let report = validate_udf_bytes(&malicious_udf, &SecurityLimits::default());
    assert!(!report.is_structurally_valid());
}

#[test]
fn rejects_zip_bomb_and_path_traversal_archives() {
    let bomb_payload = vec![b'A'; 4 * 1024 * 1024];
    let bomb_zip = common::build_zip(&[("word/document.xml", &bomb_payload)]);
    let limits = SecurityLimits {
        max_compression_ratio: 40,
        ..Default::default()
    };
    let opts = ConversionOptions {
        limits: limits.clone(),
        ..Default::default()
    };
    let err = convert_bytes(&bomb_zip, &opts).unwrap_err();
    assert!(matches!(
        err,
        udfora_convert::ConvertError::Core(CoreError::SecurityLimitExceeded(_))
    ));

    let traversal_zip = common::build_zip(&[
        ("word/document.xml", b"<w:document/>"),
        ("../../escape.txt", b"pwned"),
    ]);
    let err2 = convert_bytes(&traversal_zip, &ConversionOptions::default()).unwrap_err();
    assert!(matches!(
        err2,
        udfora_convert::ConvertError::Core(CoreError::UnsafeArchiveEntry(_))
    ));
}

#[test]
fn blocks_external_linked_resources_and_ignores_vba_macros() {
    let rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rIdExtImg" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="https://attacker.invalid/track.png" TargetMode="External"/>
</Relationships>"#;

    let body = r#"
    <w:p>
      <w:r><w:t>Belge metni güvenli kaldı.</w:t></w:r>
      <w:r>
        <w:drawing>
          <wp:inline>
            <wp:extent cx="1000000" cy="1000000"/>
            <a:graphic><a:graphicData><pic:pic><pic:blipFill><a:blip r:link="rIdExtImg"/></pic:blipFill></pic:pic></a:graphicData></a:graphic>
          </wp:inline>
        </w:drawing>
      </w:r>
    </w:p>"#;

    let docx = common::build_docx(
        body,
        &[
            ("word/_rels/document.xml.rels", rels.as_bytes()),
            ("word/vbaProject.bin", b"FAKE_VBA_MACRO_BYTES"),
        ],
    );

    let res = convert_bytes(&docx, &ConversionOptions::default()).unwrap();
    assert!(res.validation.is_structurally_valid());
    assert!(
        res.diagnostics
            .iter()
            .any(|d| d.code == "security.macros_ignored")
    );
    assert!(
        res.diagnostics
            .iter()
            .any(|d| d.code == "security.external_resource_blocked")
    );
    assert_eq!(res.source_stats.images, 0);
}

#[test]
fn rejects_out_of_bounds_and_mid_surrogate_utf16_offsets() {
    let bad_oob = r#"<?xml version="1.0" encoding="UTF-8"?>
<template format_id="1.8">
  <content><![CDATA[Merhaba
]]></content>
  <properties><pageFormat mediaSizeName="1" leftMargin="42.5" rightMargin="42.5" topMargin="42.5" bottomMargin="42.5" paperOrientation="1" headerFOffset="20.0" footerFOffset="20.0"/></properties>
  <elements resolver="hvl-default">
    <paragraph><content startOffset="0" length="99"/></paragraph>
  </elements>
  <styles/>
</template>"#;
    let z1 = common::build_zip(&[("content.xml", bad_oob.as_bytes())]);
    assert!(!validate_udf_bytes(&z1, &SecurityLimits::default()).is_structurally_valid());

    // Surrogate pair U+1F600 at UTF-16 offset 1..3; slicing at offset 2 splits the surrogate pair!
    let bad_surrogate = r#"<?xml version="1.0" encoding="UTF-8"?>
<template format_id="1.8">
  <content><![CDATA[A😀B
]]></content>
  <properties><pageFormat mediaSizeName="1" leftMargin="42.5" rightMargin="42.5" topMargin="42.5" bottomMargin="42.5" paperOrientation="1" headerFOffset="20.0" footerFOffset="20.0"/></properties>
  <elements resolver="hvl-default">
    <paragraph><content startOffset="2" length="1"/></paragraph>
  </elements>
  <styles/>
</template>"#;
    let z2 = common::build_zip(&[("content.xml", bad_surrogate.as_bytes())]);
    assert!(!validate_udf_bytes(&z2, &SecurityLimits::default()).is_structurally_valid());
}

#[test]
fn strips_source_signature_and_verification_code_from_derivative_udf() {
    let signed_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<template format_id="1.8">
  <content><![CDATA[İmzalı sentetik karar metni
]]></content>
  <properties><pageFormat mediaSizeName="1" leftMargin="42.5" rightMargin="42.5" topMargin="42.5" bottomMargin="42.5" paperOrientation="1" headerFOffset="20.0" footerFOffset="20.0"/></properties>
  <elements resolver="hvl-default">
    <paragraph><content startOffset="0" length="28"/></paragraph>
  </elements>
  <styles/>
</template>"#;
    let props_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<properties>
  <entry key="uyapdogrulamakodu">SYNTHETIC-CODE-123</entry>
  <entry key="customKey">kept</entry>
</properties>"#;

    let signed_udf = common::build_zip(&[
        ("content.xml", signed_xml.as_bytes()),
        ("documentproperties.xml", props_xml.as_bytes()),
        ("sign.sgn", b"OPAQUE_PKCS7_BYTES"),
    ]);

    let parsed = read_udf_bytes(&signed_udf, &SecurityLimits::default()).unwrap();
    assert!(parsed.inspection.signature.present);
    assert_eq!(parsed.inspection.signature.size_bytes, 18);

    let re_serialized = write_udf_bytes(&parsed.document, &UdfWriteOptions::default()).unwrap();
    assert!(
        re_serialized
            .diagnostics
            .iter()
            .any(|d| d.code == "udf.signature_not_transferred")
    );
    assert!(
        re_serialized
            .diagnostics
            .iter()
            .any(|d| d.code == "udf.verification_code_omitted")
    );

    let reparsed =
        read_udf_bytes(&re_serialized.archive_bytes, &SecurityLimits::default()).unwrap();
    assert!(!reparsed.inspection.signature.present);
    assert!(
        !reparsed
            .inspection
            .document_properties
            .contains_key("uyapdogrulamakodu")
    );
    assert_eq!(
        reparsed
            .inspection
            .document_properties
            .get("customKey")
            .map(String::as_str),
        Some("kept")
    );
}

#[test]
fn rejects_unknown_signatures_and_protects_original_files() {
    let limits = SecurityLimits::default();
    // An OLE2 header alone proves nothing: Outlook .msg and PowerPoint .ppt share it.
    assert!(
        detect_format_from_bytes(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1], &limits)
            .is_err()
    );
    assert!(detect_format_from_bytes(&[0x7F, b'E', b'L', b'F', 2, 1, 1, 0], &limits).is_err());
    assert!(detect_format_from_bytes(b"plain words without an extension hint", &limits).is_err());

    let dir = tempfile::tempdir().unwrap();
    let src_path = dir.path().join("original.docx");
    let docx = common::build_docx("<w:p><w:r><w:t>Orijinal</w:t></w:r></w:p>", &[]);
    std::fs::write(&src_path, &docx).unwrap();

    // First conversion creates original.udf cleanly.
    let res = convert_file(&src_path, None, &ConversionOptions::default()).unwrap();
    let out_path = res.output_path.unwrap();
    assert!(out_path.exists());
    // Original file bytes untouched!
    assert_eq!(std::fs::read(&src_path).unwrap(), docx);

    // Second conversion without OverwritePolicy::Allow must fail!
    let overwrite_err = convert_file(&src_path, None, &ConversionOptions::default()).unwrap_err();
    assert!(matches!(
        overwrite_err,
        udfora_convert::ConvertError::Core(CoreError::OutputAlreadyExists)
    ));

    // Targeting the source path itself must fail even when OverwritePolicy::Allow is set!
    let same_err = convert_file(
        &src_path,
        Some(&src_path),
        &ConversionOptions {
            overwrite: OverwritePolicy::Allow,
            ..Default::default()
        },
    )
    .unwrap_err();
    assert!(matches!(
        same_err,
        udfora_convert::ConvertError::Core(CoreError::OutputMatchesInput)
    ));
}
