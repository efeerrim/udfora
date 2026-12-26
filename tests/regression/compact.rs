use super::*;

// A 1-level anti-aliased pixel and the part of the border crossing it must survive.
// Reconstruct the entire page including each omitted white row before comparing it.
fn assert_round_trip(original: RgbImage, count: usize) {
    let encoded = encode(original.clone(), true, true).unwrap();
    assert_eq!(encoded.len(), count);
    let mut rebuilt =
        RgbImage::from_pixel(original.width(), original.height(), image::Rgb([255; 3]));
    let mut previous_end = 0;
    for band in encoded {
        assert!(band.top >= previous_end && band.height > 0);
        let decoded = image::load_from_memory(&band.png).unwrap().to_rgb8();
        assert_eq!(decoded.dimensions(), (original.width(), band.height));
        for (x, y, p) in decoded.enumerate_pixels() {
            rebuilt.put_pixel(x, y + band.top, *p);
        }
        previous_end = band.top + band.height;
    }
    assert_eq!(previous_end, original.height());
    assert_eq!(rebuilt, original);
}

#[test]
fn colored_header_decimal_border_and_footer_recompose_exactly() {
    let page = RgbImage::from_fn(300, 640, |x, y| {
        image::Rgb(match (x, y) {
            (_, 18..=62) => [x as u8, y as u8, 30],
            (35, 91..=199) => [0; 3],
            (128, 222) => [254; 3],
            (_, 127..=155) => [x as u8; 3],
            (60..=239, 584..=608) => [73; 3],
            _ => [255; 3],
        })
    });
    let encoded = encode(page.clone(), true, true).unwrap();
    assert_eq!(encoded[0].png[25], 2);
    assert_eq!(encoded[1].png[25], 3);
    assert_round_trip(page, 3);
}

#[test]
fn blank_pages_edge_marks_and_continuous_rules_are_never_cut() {
    let mut page = RgbImage::from_pixel(100, 640, image::Rgb([255; 3]));
    assert_round_trip(page.clone(), 1);
    page.put_pixel(50, 16, image::Rgb([0; 3]));
    page.put_pixel(50, 613, image::Rgb([0; 3]));
    assert_round_trip(page.clone(), 2);
    page.put_pixel(99, 638, image::Rgb([1; 3]));
    assert_round_trip(page.clone(), 1);
    for y in 1..640 {
        page.put_pixel(10, y, image::Rgb([255, 254, 255]));
    }
    assert_round_trip(page, 1);
}
