#![allow(dead_code)]

use std::io::{Cursor, Write};

use image::{ImageBuffer, Rgba};
use zip::write::SimpleFileOptions;

/// Builds a valid ZIP archive from `(entry_name, bytes)` pairs.
pub fn build_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zw = zip::ZipWriter::new(&mut cursor);
        let opts =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in entries {
            zw.start_file(*name, opts).unwrap();
            zw.write_all(data).unwrap();
        }
        zw.finish().unwrap();
    }
    cursor.into_inner()
}

/// Generates a synthetic lossless PNG image of `width x height` pixels.
pub fn make_synthetic_png(width: u32, height: u32, r: u8, g: u8, b: u8) -> Vec<u8> {
    let mut img = ImageBuffer::<Rgba<u8>, Vec<u8>>::new(width, height);
    for (x, y, px) in img.enumerate_pixels_mut() {
        let border = x < 2 || y < 2 || x + 2 >= width || y + 2 >= height;
        *px = if border {
            Rgba([20, 35, 60, 255])
        } else {
            Rgba([r, g, b, 255])
        };
    }
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// Generates a synthetic JPEG image of `width x height` pixels.
pub fn make_synthetic_jpeg(width: u32, height: u32) -> Vec<u8> {
    let img = image::RgbImage::from_fn(width, height, |x, y| {
        image::Rgb([(x % 255) as u8, (y % 255) as u8, 180])
    });
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
    out.into_inner()
}

/// Wraps a `<w:body>...</w:body>` fragment into a complete minimal synthetic OOXML DOCX package.
pub fn build_docx(body_inner_xml: &str, extra_parts: &[(&str, &[u8])]) -> Vec<u8> {
    let document_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
            xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"
            xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"
            xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"
            xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture">
  <w:body>
    {body_inner_xml}
  </w:body>
</w:document>"#
    );

    let content_types = r#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Default Extension="png" ContentType="image/png"/>
  <Default Extension="jpg" ContentType="image/jpeg"/>
  <Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
</Types>"#;

    let root_rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
</Relationships>"#;

    let mut entries: Vec<(&str, &[u8])> = vec![
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", root_rels.as_bytes()),
        ("word/document.xml", document_xml.as_bytes()),
    ];
    entries.extend_from_slice(extra_parts);
    build_zip(&entries)
}

/// Builds a standards-compliant minimal PDF 1.4 file with optional text lines per page
/// (empty `lines` creates a vector/scanned-style page with zero extractable text layer).
pub fn build_synthetic_pdf(pages_lines: &[&[&str]], landscape: bool) -> Vec<u8> {
    let (w, h) = if landscape {
        (841.89, 595.28)
    } else {
        (595.28, 841.89)
    };

    let mut pdf = Vec::new();
    pdf.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");

    let mut offsets: Vec<usize> = vec![0]; // 1-based xref table
    let page_count = pages_lines.len().max(1);

    // Object 1: Catalog
    offsets.push(pdf.len());
    pdf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");

    // Object 2: Pages
    let mut kids = String::new();
    for i in 0..page_count {
        let page_obj = 4 + i * 2;
        kids.push_str(&format!("{page_obj} 0 R "));
    }
    offsets.push(pdf.len());
    pdf.extend_from_slice(
        format!("2 0 obj\n<< /Type /Pages /Kids [ {kids}] /Count {page_count} >>\nendobj\n")
            .as_bytes(),
    );

    // Object 3: Standard Helvetica font with WinAnsiEncoding
    offsets.push(pdf.len());
    pdf.extend_from_slice(
        b"3 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>\nendobj\n",
    );

    // Per-page objects: page_obj = 4 + i*2, stream_obj = 5 + i*2
    for (i, lines) in pages_lines.iter().enumerate() {
        let page_obj = 4 + i * 2;
        let stream_obj = 5 + i * 2;

        let mut stream = String::new();
        // Draw a light header rule so even image-only pages render non-blank content in hayro.
        stream.push_str("0.15 0.30 0.48 rg 40 780 515 2 re f 0 0 0 rg\n");
        if !lines.is_empty() {
            stream.push_str("BT\n/F1 12 Tf\n");
            let mut y = h - 72.0;
            for line in *lines {
                let escaped = line
                    .replace('\\', "\\\\")
                    .replace('(', "\\(")
                    .replace(')', "\\)");
                stream.push_str(&format!("1 0 0 1 56 {y:.2} Tm ({escaped}) Tj\n"));
                y -= 18.0;
            }
            stream.push_str("ET\n");
        } else {
            // Draw visible geometric blocks simulating a scanned form without any text layer.
            stream.push_str("0.85 0.85 0.85 rg 56 640 480 90 re f\n");
            stream.push_str("0.2 0.2 0.2 RG 1 w 56 640 480 90 re S\n");
        }

        offsets.push(pdf.len());
        pdf.extend_from_slice(
            format!(
                "{page_obj} 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w:.2} {h:.2}] \
                 /Resources << /Font << /F1 3 0 R >> >> /Contents {stream_obj} 0 R >>\nendobj\n"
            )
            .as_bytes(),
        );

        offsets.push(pdf.len());
        pdf.extend_from_slice(
            format!(
                "{stream_obj} 0 obj\n<< /Length {} >>\nstream\n{stream}endstream\nendobj\n",
                stream.len()
            )
            .as_bytes(),
        );
    }

    let xref_offset = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n", offsets.len()).as_bytes());
    pdf.extend_from_slice(b"0000000000 65535 f \n");
    for off in &offsets[1..] {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
            offsets.len()
        )
        .as_bytes(),
    );
    pdf
}

/// Extracts `content.xml` from generated UDF bytes.
pub fn read_content_xml(udf: &[u8]) -> String {
    let archive = udfora_core::SafeZipArchive::from_bytes(
        udf,
        &udfora_core::SecurityLimits::default(),
        udfora_core::ZipEntryPolicy::RootOnly,
    )
    .unwrap();
    String::from_utf8(archive.get_bytes("content.xml").unwrap().to_vec()).unwrap()
}
