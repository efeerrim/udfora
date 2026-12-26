//! What Udfora found out: the mode and its reasons, how source and UDF differ, and diagnostics.

use iced::widget::{Column, Space, column, container, row, scrollable, text};
use iced::{Color, Element, Length};
use udfora_convert::ConversionRecommendation;
use udfora_core::{ConversionMode, Diagnostic, DiagnosticSeverity, Locale};
use udfora_render::PageComparison;
use udfora_validate::{FidelityValidationReport, VisualVerificationStatus};

use super::Ui;
use crate::app::{App, Message};
use crate::controls::ledger_heading;
use crate::jobs::Report;
use crate::preview::Side;
use crate::queue::{Insight, Item, Status};
use crate::text::percent;
use crate::theme::{BODY, SMALL};

/// More rows than anyone reads would make the window slow. The rest is counted, not hidden.
const MAX_DIAGNOSTICS: usize = 200;

pub fn view<'a>(app: &'a App, ui: Ui, item: &'a Item) -> Element<'a, Message> {
    let p = ui.palette;
    let mut content = Column::new().spacing(24);
    if let Some(report) = item.report() {
        content = content
            .push(mode_section(ui, report))
            .push(comparison_section(app, ui, report))
            .push(diagnostics_section(ui, report))
            .push(verification_section(ui, report));
    } else {
        content = content.push(insight_section(app, ui, item));
    }
    container(
        scrollable(container(content).padding([16, 20]).width(Length::Fill))
            .id("findings")
            .height(Length::Fill),
    )
    .height(Length::Fill)
    .width(Length::Fill)
    .style(p.area(p.surface))
    .into()
}

fn section<'a>(
    ui: Ui,
    title: &'a str,
    count: String,
    lines: impl IntoIterator<Item = Element<'a, Message>>,
) -> Element<'a, Message> {
    column![ledger_heading(title, count, ui.palette)]
        .extend(lines)
        .spacing(8)
        .into()
}

fn note<'a>(content: impl text::IntoFragment<'a>, ink: Color) -> Element<'a, Message> {
    text(content).size(SMALL).color(ink).into()
}

fn recommendation_lines<'a>(
    ui: Ui,
    recommendation: &'a ConversionRecommendation,
) -> Vec<Element<'a, Message>> {
    let p = ui.palette;
    let reasons = recommendation.reasons(ui.locale).iter();
    let warnings = recommendation.warnings(ui.locale).iter();
    reasons
        .map(|line| note(line, p.text_muted))
        .chain(warnings.map(|line| note(line, p.warning)))
        .collect()
}

fn insight_section<'a>(app: &App, ui: Ui, item: &'a Item) -> Element<'a, Message> {
    let p = ui.palette;
    let title = ui.tr("Önerilen biçim", "Recommended mode");
    let mut lines: Vec<Element<'a, Message>> = Vec::new();
    match &item.insight {
        Insight::Known(recommendation) if !recommendation.editable_supported && !recommendation.visual_supported => {
            lines.push(note(ui.tr("Güvenilir bir dönüşüm önerilemiyor.", "No reliable conversion is available."), p.error));
            lines.extend(recommendation_lines(ui, recommendation));
        }
        Insight::Known(recommendation) => {
            let recommended = recommendation.recommended_mode;
            lines.push(text(recommended.label(ui.locale)).size(BODY).into());
            lines.extend(recommendation_lines(ui, recommendation));
            if app.mode.explicit().is_some_and(|chosen| chosen != recommended) {
                lines.push(note(
                    ui.tr(
                        "Siz başka bir biçim seçtiniz. Udfora seçiminizi değiştirmez.",
                        "You chose another mode. Udfora will not change your choice.",
                    ),
                    p.text,
                ));
            }
        }
        Insight::Unclear(failure) => {
            lines.push(text(failure.title(ui.locale)).size(BODY).color(p.error).into());
            lines.push(note(failure.advice(ui.locale), p.text_muted));
        }
        Insight::Looking => lines.push(note(
            ui.tr("Belge inceleniyor", "Inspecting the document"),
            p.text_muted,
        )),
        Insight::Unknown | Insight::Deferred => lines.push(note(
            match &item.status {
                Status::Converting { .. } | Status::Queued(_) => ui.tr(
                    "Seçilen biçim ve nedeni, dönüştürme bitince burada görünür.",
                    "The chosen mode and the reason appear here when the conversion is done.",
                ),
                _ => ui.tr(
                    "Udfora bu belgeyi dönüştürürken inceler ve seçtiği biçimi burada açıklar.",
                    "Udfora inspects this document while converting it and explains the chosen mode here.",
                ),
            },
            p.text_muted,
        )),
    }
    section(ui, title, String::new(), lines)
}

fn mode_section<'a>(ui: Ui, report: &'a Report) -> Element<'a, Message> {
    let p = ui.palette;
    let mut lines: Vec<Element<'a, Message>> =
        vec![text(report.mode.label(ui.locale)).size(BODY).into()];
    if report.mode == ConversionMode::VisualPreservation {
        lines.push(note(
            ui.tr(
                "Bu biçim sayfaları görüntüye çevirir. Metin aranamaz veya düzenlenemez.",
                "This mode converts pages to images. Their text cannot be searched or edited.",
            ),
            p.warning,
        ));
        if let Some(dpi) = report.rendered_dpi {
            lines.push(note(format!("{dpi} DPI"), p.text_muted));
        }
    }
    match &report.recommendation {
        Some(recommendation) => {
            lines.push(note(
                ui.tr("Otomatik seçim", "Selected automatically"),
                p.text,
            ));
            lines.extend(recommendation_lines(ui, recommendation));
        }
        None => lines.push(note(
            ui.tr("Bu biçimi siz seçtiniz.", "You chose this mode."),
            p.text_muted,
        )),
    }
    section(
        ui,
        ui.tr("Kullanılan biçim", "Mode used"),
        String::new(),
        lines,
    )
}

/// One line of the comparison table.
struct Difference {
    name: &'static str,
    source: usize,
    output: usize,
    /// A count may differ for a good reason that is explained below the table.
    explained: bool,
}

fn differences(ui: Ui, fidelity: &FidelityValidationReport) -> Vec<Difference> {
    let split_merges = fidelity.vertical_merges_split;
    let line = |name, source, output, explained| Difference {
        name,
        source,
        output,
        explained,
    };
    [
        line(
            ui.tr("Paragraf", "Paragraphs"),
            fidelity.source_paragraphs,
            fidelity.output_paragraphs,
            false,
        ),
        line(
            ui.tr("Türkçe harf", "Turkish letters"),
            fidelity.turkish_chars_source,
            fidelity.turkish_chars_output,
            false,
        ),
        line(
            ui.tr("Tablo", "Tables"),
            fidelity.source_tables,
            fidelity.output_tables,
            false,
        ),
        line(
            ui.tr("Tablo satırı", "Table rows"),
            fidelity.source_table_rows,
            fidelity.output_table_rows,
            false,
        ),
        line(
            ui.tr("Hücre", "Cells"),
            fidelity.source_table_cells,
            fidelity.output_table_cells,
            split_merges,
        ),
        line(
            ui.tr("Birleşik hücre", "Merged cells"),
            fidelity.source_merged_cells,
            fidelity.output_merged_cells,
            split_merges,
        ),
        line(
            ui.tr("Çizili kenar", "Drawn borders"),
            fidelity.source_table_border_edges,
            fidelity.output_table_border_edges,
            // Neighbouring cells share an edge, and the UDF writes it on both.
            fidelity.table_borders_preserved,
        ),
        line(
            ui.tr("Bağlantı", "Links"),
            fidelity.source_hyperlinks,
            fidelity.output_hyperlinks,
            false,
        ),
        line(
            ui.tr("Görsel", "Images"),
            fidelity.source_images,
            fidelity.output_images,
            false,
        ),
        line(
            ui.tr("Sayfa sonu", "Page breaks"),
            fidelity.source_page_breaks,
            fidelity.output_page_breaks,
            false,
        ),
    ]
    .into_iter()
    .filter(|d| d.source > 0 || d.output > 0)
    .collect()
}

fn table_row<'a>(
    name: impl text::IntoFragment<'a>,
    source: impl text::IntoFragment<'a>,
    output: impl text::IntoFragment<'a>,
    ink: Color,
    output_ink: Color,
) -> Element<'a, Message> {
    row![
        text(name).size(BODY).color(ink).width(Length::Fill),
        text(source)
            .size(BODY)
            .color(ink)
            .width(72)
            .align_x(iced::Alignment::End),
        text(output)
            .size(BODY)
            .color(output_ink)
            .width(80)
            .align_x(iced::Alignment::End),
    ]
    .spacing(8)
    .into()
}

fn comparison_section<'a>(app: &App, ui: Ui, report: &'a Report) -> Element<'a, Message> {
    let p = ui.palette;
    let mut lines: Vec<Element<'a, Message>> = Vec::new();
    if let Some(line) = pixel_line(app, ui) {
        lines.push(line);
    }
    let pages = |side| app.preview.side(side).document().map(|d| d.page_count());
    let mut rows = Vec::new();
    let mut split_merges = false;
    if let Some(fidelity) = &report.validation.fidelity {
        if report.mode == ConversionMode::Editable {
            let exact = fidelity.text_order_preserved && fidelity.text_preservation_ratio >= 1.0;
            rows.push(table_row(
                ui.tr("Metin ve sıra", "Text and order"),
                "",
                if exact {
                    ui.tr("Eşleşti", "Match")
                } else {
                    ui.tr("Fark var", "Mismatch")
                },
                p.text,
                if exact { p.text } else { p.warning },
            ));
        }
        split_merges = fidelity.vertical_merges_split;
        for d in differences(ui, fidelity) {
            let differs = d.source != d.output && !d.explained;
            rows.push(table_row(
                d.name,
                d.source.to_string(),
                if differs {
                    format!("≠ {}", d.output)
                } else {
                    d.output.to_string()
                },
                p.text,
                if differs { p.warning } else { p.text },
            ));
        }
    }
    if let (Some(source), Some(output)) = (pages(Side::Source), pages(Side::Output)) {
        let differs = source != output;
        rows.push(table_row(
            ui.tr("Sayfa (önizleme)", "Pages (preview)"),
            source.to_string(),
            if differs {
                format!("≠ {output}")
            } else {
                output.to_string()
            },
            p.text,
            if differs { p.warning } else { p.text },
        ));
    }
    lines.push(table_row(
        "",
        ui.tr("Önce", "Before"),
        "UDF",
        p.text_muted,
        p.text_muted,
    ));
    lines.extend(rows);
    if split_merges {
        lines.push(note(
            ui.tr(
                "UYAP dikey birleştirmeyi desteklemediği için hücreler aradaki çizgiler kaldırılarak ayrıldı. Hücre sayıları değişebilir.",
                "UYAP does not support vertical merges. Separate cells with no dividing lines can change the cell counts.",
            ),
            p.text_muted,
        ));
    }
    lines.push(note(
        match report.mode {
            ConversionMode::VisualPreservation => ui.tr(
                "Sayılar, hazırlanan sayfalarla UDF’den geri okunan sayfaları karşılaştırır. Metnin ve sayıların okunabilirliğini kaynak belgeyle yan yana kontrol edin.",
                "Counts compare the prepared pages with pages read back from the UDF. Check text and numbers against the original side by side.",
            ),
            ConversionMode::Editable => ui.tr(
                "Önce sütunu Udfora’nın okuduğu içeriği, UDF sütunu dönüşümden geri okunan içeriği gösterir. Kaynak belgenin tamamını önizlemeyle karşılaştırın.",
                "Before shows the content Udfora extracted. UDF shows what was read back. Compare the preview with the complete original.",
            ),
        },
        p.text_muted,
    ));
    if report.mode == ConversionMode::Editable
        && app.preview.side(Side::Output).document().is_some()
    {
        lines.push(note(
            ui.tr(
                "Düzenlenebilir UDF'nin sayfaları yaklaşık çizilir. UYAP Editör sayfaları başka yerden bölebilir.",
                "Pages of an editable UDF are drawn approximately. UYAP Editor may break them elsewhere.",
            ),
            p.text_muted,
        ));
    }
    section(
        ui,
        ui.tr("Kaynak ve UDF", "Source and UDF"),
        String::new(),
        lines,
    )
}

/// The result of comparing two page images, available in Visual Preservation mode.
fn pixel_line<'a>(app: &App, ui: Ui) -> Option<Element<'a, Message>> {
    let p = ui.palette;
    if !app.preview.is_comparable() {
        return None;
    }
    let page = app.preview.page() + 1;
    let (line, ink) = match app.preview.comparison() {
        None => return None,
        Some(None) => (
            match ui.locale {
                Locale::Tr => format!("Sayfa {page} karşılaştırılamadı."),
                Locale::En => format!("Page {page} could not be compared."),
            },
            p.warning,
        ),
        Some(Some(PageComparison::ShapeDiffers)) => (
            match ui.locale {
                Locale::Tr => format!("Sayfa {page}: kaynak ile UDF'nin sayfa oranı farklı."),
                Locale::En => format!("Page {page}: source and UDF have different proportions."),
            },
            p.warning,
        ),
        Some(Some(PageComparison::Compared { regions, .. })) if regions.is_empty() => (
            match ui.locale {
                Locale::Tr => format!("Sayfa {page}: görüntüler arasında belirgin fark yok."),
                Locale::En => format!("Page {page}: no visible difference between the images."),
            },
            p.success,
        ),
        Some(Some(PageComparison::Compared {
            changed_ratio,
            regions,
        })) => {
            let share = percent(ui.locale, *changed_ratio * 100.0, 1);
            (
                match ui.locale {
                    Locale::Tr => format!(
                        "Sayfa {page}: alanın {share} kadarı farklı, {} yer UDF üzerinde işaretli.",
                        regions.len()
                    ),
                    Locale::En => format!(
                        "Page {page}: {share} of the area differs, {} places are marked on the UDF.",
                        regions.len()
                    ),
                },
                p.warning,
            )
        }
    };
    Some(text(line).size(BODY).color(ink).into())
}

fn diagnostics_section<'a>(ui: Ui, report: &'a Report) -> Element<'a, Message> {
    let p = ui.palette;
    let mut sorted: Vec<&Diagnostic> = report.diagnostics.iter().collect();
    sorted.sort_by_key(|d| std::cmp::Reverse(d.severity));
    let total = sorted.len();
    let mut lines: Vec<Element<'a, Message>> = sorted
        .into_iter()
        .take(MAX_DIAGNOSTICS)
        .map(|d| diagnostic(ui, d))
        .collect();
    if total == 0 {
        lines.push(note(
            ui.tr("Bildirilecek bir şey yok.", "Nothing to report."),
            p.text_muted,
        ));
    } else if total > MAX_DIAGNOSTICS {
        let rest = total - MAX_DIAGNOSTICS;
        lines.push(note(
            match ui.locale {
                Locale::Tr => {
                    format!("{rest} bulgu daha var. Tam liste için komut satırı aracını kullanın.")
                }
                Locale::En => {
                    format!("{rest} more findings. Use the command line tool for the full list.")
                }
            },
            p.warning,
        ));
    }
    section(ui, ui.tr("Bulgular", "Findings"), total.to_string(), lines)
}

fn diagnostic<'a>(ui: Ui, diagnostic: &'a Diagnostic) -> Element<'a, Message> {
    let p = ui.palette;
    let (severity, ink) = match diagnostic.severity {
        DiagnosticSeverity::Error => (ui.tr("Hata", "Error"), p.error),
        DiagnosticSeverity::Warning => (ui.tr("Uyarı", "Warning"), p.warning),
        DiagnosticSeverity::Info => (ui.tr("Bilgi", "Note"), p.text_muted),
    };
    let location = match diagnostic.location.as_str() {
        "document" => ui.tr("Belge", "Document"),
        part => part,
    };
    column![
        row![
            text(severity).size(SMALL).color(ink),
            Space::new().width(Length::Fill),
            text(location).size(SMALL).color(p.text_muted),
        ]
        .spacing(8),
        text(diagnostic.message(ui.locale)).size(BODY),
        text(&diagnostic.code).size(SMALL).color(p.text_muted),
    ]
    .spacing(2)
    .into()
}

fn verification_section<'a>(ui: Ui, report: &'a Report) -> Element<'a, Message> {
    let p = ui.palette;
    let line = match &report.validation.visual.outcome {
        VisualVerificationStatus::Unavailable {
            reason_en,
            reason_tr,
        } => note(ui.tr(reason_tr, reason_en), p.text_muted),
        VisualVerificationStatus::Compared {
            pages_compared,
            passed,
            ..
        } => note(
            match (ui.locale, passed) {
                (Locale::Tr, true) => {
                    format!("{pages_compared} sayfa karşılaştırıldı, sonuç uygun.")
                }
                (Locale::Tr, false) => {
                    format!("{pages_compared} sayfa karşılaştırıldı, belirgin fark var.")
                }
                (Locale::En, true) => {
                    format!("{pages_compared} pages compared, result acceptable.")
                }
                (Locale::En, false) => {
                    format!("{pages_compared} pages compared, visible differences.")
                }
            },
            if *passed { p.success } else { p.warning },
        ),
    };
    section(
        ui,
        ui.tr("UYAP Editör'de görünüm", "Appearance in UYAP Editor"),
        String::new(),
        [line],
    )
}
