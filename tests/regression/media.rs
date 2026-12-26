use std::io::Cursor;

use crate::common;
use image::{ImageFormat, Rgb, RgbImage};
use tiff::encoder::{TiffEncoder, colortype};
use udfora_convert::{ConversionOptions, ConvertError, convert_bytes};
use udfora_core::{ConversionMode, CoreError, SecurityLimits, SourceFormat};
use udfora_udf::read_udf_bytes;

fn visual() -> ConversionOptions {
    ConversionOptions {
        mode: ConversionMode::VisualPreservation,
        visual_dpi: 96,
        ..Default::default()
    }
}

#[test]
fn photo_formats_require_visual_mode_and_round_trip_as_one_image() {
    for (encoding, expected) in [
        (ImageFormat::Png, SourceFormat::Png),
        (ImageFormat::Jpeg, SourceFormat::Jpeg),
        (ImageFormat::Bmp, SourceFormat::Bmp),
        (ImageFormat::WebP, SourceFormat::Webp),
    ] {
        let mut bytes = Cursor::new(Vec::new());
        RgbImage::from_pixel(120, 80, Rgb([33, 99, 144]))
            .write_to(&mut bytes, encoding)
            .unwrap();
        let input = bytes.into_inner();
        assert!(matches!(
            convert_bytes(&input, &ConversionOptions::default()),
            Err(ConvertError::UnsupportedModeForFormat { .. })
        ));
        let result = convert_bytes(&input, &visual()).unwrap();
        assert_eq!(result.source_format, expected);
        result.ensure_writable(false).unwrap();
        let parsed = read_udf_bytes(&result.udf_bytes, &SecurityLimits::default()).unwrap();
        assert_eq!(parsed.inspection.stats.images, 1);
        assert_eq!(parsed.inspection.stats.page_breaks, 0);
    }
}

#[cfg(feature = "heic")]
#[test]
fn heif_still_images_preserve_orientation_color_and_transparency_on_paper() {
    let cases: &[(&[u8], bool, bool)] = &[
        (include_bytes!("../fixtures/blocks.heic"), false, false),
        (include_bytes!("../fixtures/rotated.heic"), true, false),
        (include_bytes!("../fixtures/thumbnail.heic"), false, false),
        (include_bytes!("../fixtures/alpha.heic"), false, true),
    ];
    for &(bytes, rotated, alpha) in cases {
        assert!(matches!(
            convert_bytes(bytes, &ConversionOptions::default()),
            Err(ConvertError::UnsupportedModeForFormat { .. })
        ));
        let output = convert_bytes(bytes, &visual()).unwrap();
        assert_eq!(output.source_format, SourceFormat::Heic);
        output.ensure_writable(false).unwrap();
        let udf = read_udf_bytes(&output.udf_bytes, &SecurityLimits::default()).unwrap();
        assert_eq!(udf.inspection.stats.images, 1);
        let image = &udf.document.resources[0];
        assert_eq!(image.media_type, "image/png");
        let rgb = image::load_from_memory(&image.bytes).unwrap().to_rgb8();
        let (size, red, blue, paper) = if rotated {
            ((64, 96), (10, 70), (48, 12), (10, 10))
        } else {
            ((96, 64), (10, 10), (70, 48), (70, 10))
        };
        assert_eq!(rgb.dimensions(), size);
        for ((x, y), expected) in [
            (red, [219, 17, 17]),
            (blue, [20, 40, 225]),
            (paper, [if alpha { 255 } else { 250 }; 3]),
        ] {
            let actual = rgb.get_pixel(x, y).0;
            assert!(
                actual
                    .into_iter()
                    .zip(expected)
                    .all(|(a, b)| a.abs_diff(b) <= 3),
                "{x},{y} {actual:?}"
            );
        }
    }
}

#[test]
fn heif_does_not_drop_a_second_photo_or_a_timed_sequence() {
    let collection = include_bytes!("../fixtures/collection.heic");
    let mut sequence = include_bytes!("../fixtures/blocks.heic").to_vec();
    sequence[16..20].copy_from_slice(b"msf1");
    let mut movie = include_bytes!("../fixtures/blocks.heic").to_vec();
    movie.extend_from_slice(b"\0\0\0\x08moov");
    for input in [collection.as_slice(), &sequence, &movie] {
        assert!(matches!(
            convert_bytes(input, &visual()),
            Err(ConvertError::Core(CoreError::UnsupportedFormat(_)))
        ));
    }
}

#[cfg(feature = "heic")]
#[test]
fn heif_checks_input_size_pixels_and_truncation_before_output() {
    let input = include_bytes!("../fixtures/blocks.heic");
    for limits in [
        SecurityLimits {
            max_image_pixels: 96 * 64 - 1,
            ..Default::default()
        },
        SecurityLimits {
            max_image_bytes: input.len() - 1,
            ..Default::default()
        },
        SecurityLimits {
            max_image_dimension: 95,
            ..Default::default()
        },
    ] {
        let options = ConversionOptions { limits, ..visual() };
        assert!(matches!(
            convert_bytes(input, &options),
            Err(ConvertError::Core(CoreError::SecurityLimitExceeded(_)))
        ));
    }
    for end in [16, 28, 74, 120, 310, input.len() - 1] {
        assert!(convert_bytes(&input[..end], &visual()).is_err());
    }
}

#[cfg(not(feature = "heic"))]
#[test]
fn heif_build_without_a_decoder_refuses_a_valid_still_image() {
    let bytes = include_bytes!("../fixtures/blocks.heic");
    assert!(matches!(
        convert_bytes(bytes, &visual()),
        Err(ConvertError::Core(CoreError::UnsupportedFormat(_)))
    ));
    assert!(!udfora_convert::SOURCE_FORMATS.contains(&SourceFormat::Heic));
}

#[test]
fn multi_page_tiff_keeps_both_frames_and_the_page_boundary() {
    let mut bytes = Cursor::new(Vec::new());
    {
        let mut encoder = TiffEncoder::new(&mut bytes).unwrap();
        for shade in [64, 192] {
            encoder
                .write_image::<colortype::Gray8>(80, 120, &[shade; 9600])
                .unwrap();
        }
    }
    let result = convert_bytes(bytes.get_ref(), &visual()).unwrap();
    result.ensure_writable(false).unwrap();
    let parsed = read_udf_bytes(&result.udf_bytes, &SecurityLimits::default()).unwrap();
    assert_eq!(parsed.inspection.stats.images, 2);
    assert_eq!(parsed.inspection.stats.page_breaks, 1);
}

#[test]
fn pages_never_substitutes_a_thumbnail_for_a_document() {
    let jpg = common::make_synthetic_jpeg(120, 200);
    let doc = ("Index/Document.iwa", &b"synthetic"[..]);
    let thumbnail = common::build_zip(&[doc, ("preview.jpg", &jpg)]);
    assert!(convert_bytes(&thumbnail, &visual()).is_err());
    let pdf = common::build_synthetic_pdf(&[&["Page 1"], &["Page 2"]], false);
    let input = common::build_zip(&[doc, ("QuickLook/Preview.pdf", &pdf)]);
    let result = convert_bytes(&input, &visual()).unwrap();
    result.ensure_writable(false).unwrap();
    assert_eq!(result.source_format, SourceFormat::Pages);
    assert_eq!(result.source_stats.images, 2);
    assert!(
        result
            .diagnostics
            .iter()
            .any(|d| d.code == "pages.rendered_from_preview")
    );
}

#[test]
fn html_preserves_visible_table_and_turkish_entities_without_active_content() {
    let html = r#"<!doctype html><html><head><meta charset="utf-8"></head>
        <body><script>hiddenScript()</script><p>İzmir &amp; Çeşme</p>
        <table><tr><th colspan="2">Ölçüm</th></tr><tr><td>A</td><td>12</td></tr></table>
        </body></html>"#;
    let result = convert_bytes(html.as_bytes(), &ConversionOptions::default()).unwrap();
    result.ensure_writable(false).unwrap();
    let parsed = read_udf_bytes(&result.udf_bytes, &SecurityLimits::default()).unwrap();
    let text = parsed.document.plain_text();
    assert!(text.contains("İzmir & Çeşme") && text.contains("Ölçüm"));
    assert!(!text.contains("hiddenScript"));
    assert_eq!(parsed.inspection.stats.merged_cells, 1);
    assert!(
        result
            .diagnostics
            .iter()
            .any(|d| d.code == "html.script_ignored")
    );
}

#[test]
fn html_external_image_loss_blocks_default_output_and_redacts_location() {
    let html = br#"<html><body><p>Item</p><img src="https://example.invalid/private-photo.png" alt="Photo"></body></html>"#;
    let result = convert_bytes(html, &ConversionOptions::default()).unwrap();
    assert!(result.ensure_writable(false).is_err());
    assert!(
        result
            .diagnostics
            .iter()
            .any(|d| d.code == "html.image_not_embedded")
    );
    assert!(!format!("{:?}", result.diagnostics).contains("private-photo"));
}

#[test]
fn truncated_utf16_docx_is_rejected_even_with_a_complete_closing_tag() {
    let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>İzmir</w:t></w:r></w:p></w:body></w:document>"#;
    let mut bytes = vec![0xff, 0xfe];
    bytes.extend(xml.encode_utf16().flat_map(u16::to_le_bytes));
    let convert = |part: &[u8]| {
        convert_bytes(
            &common::build_zip(&[("word/document.xml", part)]),
            &ConversionOptions::default(),
        )
    };
    assert!(convert(&bytes).is_ok());
    bytes.push(0x20);
    assert!(matches!(convert(&bytes), Err(ConvertError::InvalidDocx(_))));
}

#[test]
fn fifty_a4_pages_leave_headroom_for_the_editor_and_xml() {
    // At 91 DPI the 50-page RGB fixture exhausted UYAP 5.4.20's 200 MiB heap.
    let dpi = udfora_render::compute_uyap_safe_dpi(50, 150, 595.28, 841.89);
    assert!((72..=76).contains(&dpi));
    assert_eq!(
        udfora_render::compute_uyap_safe_dpi(1, 150, 595.28, 841.89),
        150
    );
}

#[test]
fn a_small_stamp_in_the_pdf_header_cannot_be_waived_as_a_logo() {
    use lopdf::{Object, Stream, dictionary};
    use udfora_convert::recommend_conversion;
    let input = common::build_synthetic_pdf(&[&["Synthetic report"]], false);
    let mut pdf = lopdf::Document::load_mem(&input).unwrap();
    let stamp = pdf.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "Width" => 32, "Height" => 32,
            "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8,
        },
        (0..1024)
            .map(|p| if p % 3 == 0 { 0 } else { 255 })
            .collect(),
    ));
    let page_id = pdf.get_pages()[&1];
    let mut content = pdf.get_page_content(page_id);
    content.extend_from_slice(b"\nq 48 0 0 48 490 770 cm /Stamp Do Q\n");
    let stream = pdf.add_object(Stream::new(dictionary! {}, content));
    let page = pdf.get_object_mut(page_id).unwrap().as_dict_mut().unwrap();
    page.set("Contents", Object::Reference(stream));
    page.get_mut(b"Resources")
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .set(
            "XObject",
            dictionary! { "Stamp" => Object::Reference(stamp) },
        );
    let mut bytes = Vec::new();
    pdf.save_to(&mut bytes).unwrap();
    let result = convert_bytes(&bytes, &ConversionOptions::default()).unwrap();
    assert!(
        result
            .diagnostics
            .iter()
            .any(|d| d.code == "pdf.letterhead_images_omitted")
    );
    assert!(result.ensure_writable(false).is_err());
    let rec = recommend_conversion(&bytes, None, &SecurityLimits::default()).unwrap();
    assert_eq!(rec.recommended_mode, ConversionMode::VisualPreservation);
    convert_bytes(&bytes, &visual())
        .unwrap()
        .ensure_writable(false)
        .unwrap();
}

#[test]
fn the_recommendation_discloses_a_vertical_merge_even_without_other_changes() {
    let cell = |contents: &str, merge: &str| {
        format!(
            r#"<w:tr><w:tc><w:tcPr><w:vMerge w:val="{merge}"/></w:tcPr><w:p><w:r><w:t>{contents}</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>Alan</w:t></w:r></w:p></w:tc></w:tr>"#
        )
    };
    let body = format!(
        r#"<w:tbl><w:tblGrid><w:gridCol w:w="2500"/><w:gridCol w:w="2500"/></w:tblGrid>{}{}</w:tbl>"#,
        cell("İmza", "restart"),
        cell("", "continue")
    );
    let input = common::build_docx(&body, &[]);
    let rec =
        udfora_convert::recommend_conversion(&input, None, &SecurityLimits::default()).unwrap();
    assert!(
        rec.reasons_en
            .iter()
            .any(|r| r.contains("Vertically merged"))
    );
    assert!(rec.reasons_tr.iter().any(|r| r.contains("dikey")));
}

#[test]
fn hundred_page_pdf_fits_a_single_udf_without_losing_page_boundaries() {
    use lopdf::{Object, Stream};
    use udfora_document::{Block, Inline};
    // At 72 DPI, 100 A4 pages in RGB require about 144 MiB just for their pixels.
    // Four edge marks detect cropping. Seven black/white squares encode the page number.
    let names: Vec<_> = (1..=100)
        .map(|p| format!("Synthetic court registry {p:03}"))
        .collect();
    let lines: Vec<_> = names.iter().map(|name| [name.as_str()]).collect();
    let pages: Vec<_> = lines.iter().map(|line| line.as_slice()).collect();
    let mut document =
        lopdf::Document::load_mem(&common::build_synthetic_pdf(&pages, false)).unwrap();
    for (number, page) in document.get_pages() {
        let mut content = document.get_page_content(page);
        content.extend_from_slice(
            b"\n0 g 2 2 8 8 re f 585 2 8 8 re f 2 832 8 8 re f 585 832 8 8 re f\n",
        );
        for bit in 0..7 {
            if number & (1 << bit) != 0 {
                content.extend_from_slice(format!("{} 720 10 10 re f\n", 50 + 15 * bit).as_bytes());
            }
        }
        let id = document.add_object(Stream::new(lopdf::Dictionary::new(), content));
        document
            .get_object_mut(page)
            .unwrap()
            .as_dict_mut()
            .unwrap()
            .set("Contents", Object::Reference(id));
    }
    let mut pdf = Vec::new();
    document.save_to(&mut pdf).unwrap();
    let result = convert_bytes(&pdf, &visual()).unwrap();
    result.ensure_writable(false).unwrap();
    let structure = &result.validation.structural;
    let stats = structure.stats.as_ref().unwrap();
    assert_eq!(stats.images, 100);
    assert_eq!(stats.page_breaks, 99);
    assert!((49_000_000..51_000_000).contains(&structure.estimated_uyap_image_heap_bytes));
    assert!(result.intermediate_document.resources.iter().all(|image| {
        image.media_type == "image/png" && image.bytes.get(24..26) == Some(&[8, 3])
    }));
    let written = read_udf_bytes(&result.udf_bytes, &SecurityLimits::default())
        .unwrap()
        .document;
    assert_eq!(written.body.len(), 199);
    for (index, block) in written.body.iter().enumerate() {
        if index % 2 == 1 {
            assert!(matches!(block, Block::PageBreak));
            continue;
        }
        let Block::Paragraph(p) = block else {
            panic!("missing page at {index}")
        };
        let [Inline::Image(image)] = p.inlines.as_slice() else {
            panic!("missing page image at {index}")
        };
        let bytes = &written.find_resource(&image.resource_id).unwrap().bytes;
        let pixels = image::load_from_memory(bytes).unwrap().to_luma8();
        let (w, h) = pixels.dimensions();
        assert!(image.width_pt > 0.0 && image.height_pt > 0.0);
        assert!((image.width_pt / image.height_pt - 595.28 / 841.89).abs() < 0.003);
        for (x, y) in [(6, 6), (w - 6, 6), (6, h - 6), (w - 6, h - 6)] {
            assert!(
                pixels.get_pixel(x, y)[0] < 32,
                "cropped corner {x},{y} at {index}"
            );
        }
        let mut number = 0;
        for bit in 0..7 {
            if pixels.get_pixel(55 + 15 * bit, h - 725)[0] < 32 {
                number |= 1 << bit;
            }
        }
        assert_eq!(number, index / 2 + 1);
    }
}

#[test]
fn audit_animated_inputs_cannot_be_recommended_or_saved_as_one_frame() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    // Two synthetic 32x32 frames, red then blue, encoded as WebP and APNG.
    for encoded in [
        "UklGRoQAAABXRUJQVlA4WAoAAAACAAAAHwAAHwAAQU5JTQYAAAAAAAAAAABBTk1GKAAAAAAAAAAAAB8AAB8AALwCAAJWUDhMDwAAAC8fwAcABxD9j/4HIqL/AQBBTk1GKAAAAAAAAAAAAB8AAB8AALwCAABWUDhMDwAAAC8fwAcABxDR//4HIqL/AQA=",
        "iVBORw0KGgoAAAANSUhEUgAAACAAAAAgCAIAAAD8GO2jAAAACGFjVEwAAAACAAAAAPONk3AAAAAaZmNUTAAAAAAAAAAgAAAAIAAAAAAAAAAAArwD6AAAh2vlZAAAAChJREFUeJztzTEBAAAIwzDAv2cwwb5UQNNb2Sb8BwAAAAAAAAAAAG8do8QBP4tgIzoAAAAaZmNUTAAAAAEAAAAgAAAAIAAAAAAAAAAAArwD6AAAHBgPsAAAAC1mZEFUAAAAAnic7c0xAQAACMOwgX/PYAK+VEBTyeSzfr0DAAAAAAAAAACAwxahxgE/vtk2ywAAAABJRU5ErkJggg==",
    ] {
        let bytes = STANDARD.decode(encoded).unwrap();
        assert!(
            udfora_convert::recommend_conversion(&bytes, None, &SecurityLimits::default()).is_err()
        );
        assert!(convert_bytes(&bytes, &visual()).is_err());
    }
}
