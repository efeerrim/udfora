use super::*;

fn shown(code: &str, value: f64, conventions: Conventions) -> String {
    let rendered = NumberFormat::parse(code, conventions).render(value, false);
    assert!(
        matches!(
            rendered.exactness,
            Exactness::Exact | Exactness::Approximate
        ),
        "{code:?} was not rendered: {rendered:?}"
    );
    rendered.text
}

fn assert_shown(conventions: Conventions, cases: &[(&str, f64, &str)]) {
    for (code, value, expected) in cases {
        assert_eq!(
            shown(code, *value, conventions),
            *expected,
            "{value} with {code:?}"
        );
    }
}

#[test]
fn turkish_amounts_use_turkish_separators_and_keep_every_digit() {
    assert_shown(
        Conventions::Turkish,
        &[
            ("#,##0.00", 1234567.891, "1.234.567,89"),
            ("#,##0.00", 0.0, "0,00"),
            ("#,##0", 999.5, "1.000"),
            ("0.00", 1.005, "1,01"),
            ("#,##0.00 \"TL\"", 12500.0, "12.500,00 TL"),
            ("#,##0.00\\ \"₺\"", -1234.5, "-1.234,50 ₺"),
            ("[$₺-41F]#,##0.00", 99.9, "₺99,90"),
            ("#,##0.00\\ [$₺-41F]", 99.9, "99,90 ₺"),
            ("[$€-2]\\ #,##0.00", 5.0, "€ 5,00"),
            ("%0.00", 0.1525, "%15,25"),
            ("0%", 0.18, "18%"),
            ("0.000", 0.0005, "0,001"),
            ("000\"-\"00", 12345.0, "123-45"),
        ],
    );
}

#[test]
fn sections_decide_sign_zero_colour_and_literals() {
    assert_shown(
        Conventions::English,
        &[
            ("#,##0.00;(#,##0.00)", -1234.5, "(1,234.50)"),
            ("#,##0.00_);(#,##0.00)", 1234.5, "1,234.50"),
            ("0.00;-0.00;\"yok\"", 0.0, "yok"),
            ("0;-0;;@", 0.0, ""),
            (";;;", 42.0, ""),
            ("[>=1000]#,##0;[<0]\"eksi \"0;0.0", 1500.0, "1,500"),
            ("[>=1000]#,##0;[<0]\"eksi \"0;0.0", 12.34, "12.3"),
            ("\"Dosya No: \"0000", 42.0, "Dosya No: 0042"),
            ("(000) 000 00 00", 2123456789.0, "(212) 345 67 89"),
            ("0.0,", 12345.0, "12.3"),
            ("#,##0.0,,\"M\"", 12_345_678.0, "12.3M"),
            ("0", 12345678901.0, "12345678901"),
            ("General\" adet\"", 3.0, "3 adet"),
        ],
    );
    let red = NumberFormat::parse("0.00;[Red]-0.00", Conventions::English);
    assert_eq!(red.render(-1.0, false).color, Color::from_hex("FF0000"));
    assert_eq!(red.render(1.0, false).color, None);
}

/// Excel prints the minus of a value that rounds to zero; dropping it would turn a negative
/// balance into a clean zero.
#[test]
fn a_negative_value_that_rounds_to_zero_keeps_its_sign() {
    assert_shown(
        Conventions::Turkish,
        &[("0.00", -0.001, "-0,00"), ("0.00", -0.0, "0,00")],
    );
}

#[test]
fn scientific_and_fraction_codes_match_excel() {
    assert_shown(
        Conventions::English,
        &[
            ("0.00E+00", 12345.0, "1.23E+04"),
            ("0.00E+00", 0.00012345, "1.23E-04"),
            ("0.00E-00", 12345.0, "1.23E04"),
            ("##0.0E+0", 12345.0, "12.3E+3"),
            ("0E+0", 9.9e9, "1E+10"),
            ("# ?/?", 1.5, "1 1/2"),
            ("# ?/?", 0.456, "1/2"),
            ("# ??/??", 0.456, "26/57"),
            ("# ???/???", 0.456, "57/125"),
            ("# ?/?", 3.0, "3"),
            ("# ?/8", 0.3, "2/8"),
            ("# ?/?", -2.25, "-2 1/4"),
        ],
    );
}

#[test]
fn dates_follow_the_1900_calendar_including_its_leap_day() {
    assert_shown(
        Conventions::Turkish,
        &[
            ("dd.mm.yyyy", 1.0, "01.01.1900"),
            ("dd.mm.yyyy", 60.0, "29.02.1900"),
            ("dd.mm.yyyy", 61.0, "01.03.1900"),
            ("dd.mm.yyyy", 45292.0, "01.01.2024"),
            ("dd/mm/yyyy", 45292.0, "01.01.2024"),
            ("d mmmm yyyy dddd", 45350.0, "28 Şubat 2024 Çarşamba"),
            ("d mmm yy", 45520.0, "16 Ağu 24"),
            ("dd.mm.yyyy", 2958465.0, "31.12.9999"),
            ("[$-409]d mmmm yyyy", 45520.0, "16 August 2024"),
            ("d \"Mayıs\" yyyy", 45431.0, "19 Mayıs 2024"),
        ],
    );
    let format = NumberFormat::parse("dd.mm.yyyy", Conventions::Turkish);
    assert_eq!(format.render(43830.0, true).text, "01.01.2024");
}

#[test]
fn times_distinguish_minutes_from_months_and_do_not_roll_early() {
    assert_shown(
        Conventions::Turkish,
        &[
            ("dd.mm.yyyy hh:mm", 45292.604861111, "01.01.2024 14:31"),
            ("hh:mm:ss", 0.999988, "23:59:59"),
            ("mm:ss", 0.0109375, "15:45"),
            ("h \"saat\" m \"dakika\"", 0.5625, "13 saat 30 dakika"),
            ("[h]:mm", 1.5, "36:00"),
            ("[mm]:ss", 0.05, "72:00"),
            ("hh:mm:ss.000", 0.5000001, "12:00:00,009"),
            ("h:mm AM/PM", 0.0, "12:00 ÖÖ"),
            ("h:mm AM/PM", 0.75, "6:00 ÖS"),
            ("[$-409]h:mm AM/PM", 0.75, "6:00 PM"),
        ],
    );
}

#[test]
fn built_in_ids_follow_the_region_and_flag_it_when_unknown() {
    let shown = |id, value, conventions| {
        let format = NumberFormat::builtin(id, conventions).expect("known id");
        let rendered = format.render(value, false);
        (rendered.text, rendered.region_dependent)
    };
    let cases = [
        (14, 45292.0, "01.01.2024", "1/1/2024", "2024-01-01"),
        (9, 0.18, "%18", "18%", "18%"),
        (15, 45520.0, "16.Ağu.24", "16-Aug-24", "16-Aug-24"),
        (
            22,
            45292.25,
            "01.01.2024 06:00",
            "1/1/2024 6:00",
            "2024-01-01 06:00",
        ),
        (39, -5.5, "-5,50", "(5.50)", "(5.50)"),
    ];
    for (id, value, turkish, english, unstated) in cases {
        assert_eq!(shown(id, value, Conventions::Turkish).0, turkish);
        assert_eq!(shown(id, value, Conventions::English).0, english);
        assert_eq!(
            shown(id, value, Conventions::Unstated),
            (unstated.to_string(), true)
        );
    }
    assert!(!shown(1, 5.0, Conventions::Unstated).1);
    assert!(NumberFormat::builtin(44, Conventions::Turkish).is_none());
    assert!(NumberFormat::builtin(163, Conventions::Turkish).is_none());
}

#[test]
fn general_shows_at_most_eleven_characters_like_excel() {
    let format = NumberFormat::general(Conventions::Turkish);
    for (value, text, rounded) in [
        (0.1 + 0.2, "0,3", false),
        (1234.5, "1234,5", false),
        (1.0 / 3.0, "0,333333333", true),
        (12345678901.0, "12345678901", false),
        (123456789012.0, "1,23457E+11", true),
        (0.00001, "0,00001", false),
        (0.0000123456, "1,23456E-05", false),
        (-1234567.891, "-1234567,891", false),
    ] {
        let rendered = format.render(value, false);
        assert_eq!((rendered.text.as_str(), rendered.rounded), (text, rounded));
    }
}

/// Showing something plausible for a code that was not understood is the worst outcome, so the
/// plain value is returned together with a verdict the caller must report.
#[test]
fn codes_that_are_not_understood_are_never_guessed() {
    let long = "0".repeat(300);
    for code in [
        "0.0.0",
        "[$-1070000]d mmmm yyyy",
        "ggge",
        "0;0;0;@;0",
        "[=1]0;[=2]0;[=3]0;0",
        long.as_str(),
    ] {
        let rendered = NumberFormat::parse(code, Conventions::Turkish).render(45292.5, false);
        assert_eq!(rendered.exactness, Exactness::Unsupported, "{code:?}");
        assert_eq!(rendered.text, "45292,5", "{code:?}");
    }
    for value in [-1.0, 2_958_466.0, 1e300] {
        let rendered = NumberFormat::parse("dd.mm.yyyy", Conventions::Turkish).render(value, false);
        assert_eq!(rendered.exactness, Exactness::InvalidDate, "{value}");
    }
}

#[test]
fn any_code_and_value_is_rendered_without_panicking() {
    let pieces = [
        "0",
        "#",
        "?",
        ".",
        ",",
        "%",
        "E+",
        "/",
        ";",
        "[h]",
        "[$₺-41F]",
        "[Red]",
        "[>1]",
        "y",
        "mm",
        "ddd",
        "ss",
        ".0",
        "AM/PM",
        "\"ş\"",
        "\\",
        "_",
        "*",
        "@",
        "General",
        "ğ",
        "[",
        "]",
        "\"",
        "16",
    ];
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = |bound: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % bound as u64) as usize
    };
    let values = [
        0.0,
        -0.0,
        1.0,
        -1.5,
        0.1,
        1e-300,
        1e300,
        -1e15,
        60.0,
        45292.5,
        f64::MAX,
        f64::MIN_POSITIVE,
    ];
    for _ in 0..20_000 {
        let code: String = (0..1 + next(7))
            .map(|_| pieces[next(pieces.len())])
            .collect();
        let format = NumberFormat::parse(&code, Conventions::Turkish);
        for value in values {
            let text = format.render(value, next(2) == 0).text;
            assert!(text.len() < 4_096, "{code:?} expands {value} too far");
        }
        let _ = format.text_display();
    }
}
