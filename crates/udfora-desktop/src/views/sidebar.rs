//! The list of documents, the mode and the main button.

use iced::widget::{Space, column, container, row, scrollable, text};
use iced::{Alignment, Color, Element, Length, Padding};
use udfora_convert::ModeSupport;

use super::Ui;
use crate::app::{App, Message, Office, SIDEBAR_WIDTH};
use crate::controls::{Look, control, label, ledger_heading, radio_row, segments, single_line};
use crate::queue::{Item, NextStep, Status};
use crate::text::{FailureKind, ModeChoice, elide_middle};
use crate::theme::{BODY, SMALL};

pub fn view(app: &App, ui: Ui) -> Element<'_, Message> {
    let p = ui.palette;
    let items = app.queue.items();
    let list = column(items.iter().map(|item| entry(app, ui, item)));
    let add = label(ui.tr("Belge ekle", "Add documents"), Look::Secondary, p)
        .width(Length::Fill)
        .on_press(Message::PickFiles);
    let top = if app.window.height < 550.0 {
        column![add]
    } else {
        column![
            add,
            ledger_heading(ui.tr("Belgeler", "Documents"), items.len().to_string(), p)
        ]
        .spacing(12)
    };
    container(column![
        container(top).padding(Padding::from(16).bottom(0)),
        scrollable(list)
            .id("documents")
            .width(Length::Fill)
            .height(Length::Fill),
        container(modes(app, ui)).padding(Padding::from([8, 4])),
        container(actions(app, ui)).padding(Padding::from(16).top(4)),
    ])
    .width(if app.is_compact() {
        Length::Fill
    } else {
        Length::Fixed(SIDEBAR_WIDTH)
    })
    .height(Length::Fill)
    .style(p.area(p.surface))
    .into()
}

fn entry<'a>(app: &App, ui: Ui, item: &'a Item) -> Element<'a, Message> {
    let p = ui.palette;
    let selected = app.selected == Some(item.id);
    let (status, ink) = status_line(ui, &item.status);
    let description = control(
        column![
            single_line(
                elide_middle(&item.name, if app.is_compact() { 60 } else { 23 }),
                BODY,
                p.text
            ),
            single_line(status, SMALL, ink),
        ]
        .spacing(2),
        Look::Row,
        p,
    )
    .padding([8, 16])
    .on_press(Message::Select(item.id));
    let action = if item.is_busy() {
        let stoppable = !matches!(item.status, Status::Converting { cancelling: true });
        label(ui.tr("Durdur", "Stop"), Look::Quiet, p)
            .on_press_maybe(stoppable.then_some(Message::Cancel(item.id)))
    } else {
        label(ui.tr("Kaldır", "Remove"), Look::Quiet, p).on_press(Message::Remove(item.id))
    };
    let line = row![description, action]
        .spacing(4)
        .padding(Padding::default().right(8))
        .align_y(Alignment::Center);
    let background = if selected { p.well } else { p.surface };
    container(line).style(p.area(background)).into()
}

fn status_line(ui: Ui, status: &Status) -> (String, Color) {
    let p = ui.palette;
    match status {
        Status::Ready => (ui.tr("Hazır", "Ready").to_owned(), p.text_muted),
        Status::Queued(_) => (ui.tr("Sırada", "Waiting").to_owned(), p.text_muted),
        Status::Converting { cancelling: false } => {
            (ui.tr("Dönüştürülüyor", "Converting").to_owned(), p.accent)
        }
        Status::Converting { cancelling: true } => {
            (ui.tr("Durduruluyor", "Stopping").to_owned(), p.text_muted)
        }
        Status::Completed(report) => {
            if report.mode == udfora_core::ConversionMode::VisualPreservation {
                return (
                    ui.tr("Görsel UDF, metin aranamaz", "Image UDF, no text search")
                        .to_owned(),
                    p.warning,
                );
            }
            let reviewed = report
                .validation
                .fidelity
                .as_ref()
                .is_some_and(|f| f.text_order_preserved && f.text_preservation_ratio >= 1.0);
            if reviewed {
                (
                    ui.tr("Düzenlenebilir UDF", "Editable UDF").to_owned(),
                    p.success,
                )
            } else {
                (
                    ui.tr("Metni kontrol edin", "Check the text").to_owned(),
                    p.warning,
                )
            }
        }
        Status::Refused(_) => (
            ui.tr("Doğrulamadan geçmedi", "Did not pass validation")
                .to_owned(),
            p.error,
        ),
        Status::Failed(failure) | Status::Rejected(failure) => {
            let title = match failure.kind {
                FailureKind::SpreadsheetPrint => ui.tr("Baskıda kayıp riski", "Print loss risk"),
                _ => failure.title(ui.locale),
            };
            (title.to_owned(), p.error)
        }
        Status::Cancelled => (ui.tr("Durduruldu", "Stopped").to_owned(), p.text_muted),
    }
}

fn modes(app: &App, ui: Ui) -> Element<'_, Message> {
    let p = ui.palette;
    let mut content = column![
        container(ledger_heading(
            ui.tr("Dönüştürme biçimi", "Conversion mode"),
            "",
            p
        ))
        .padding(Padding::from([0, 12]).bottom(4)),
    ];
    let warning = obstacle(app, ui);
    if app.is_compact() {
        content = content.push(
            container(segments(
                ModeChoice::ALL.map(|mode| (mode, mode.label(ui.locale))),
                app.mode,
                p,
                Message::SetMode,
            ))
            .padding([4, 12]),
        );
        if warning.is_none() {
            content = content.push(
                container(
                    text(app.mode.description(ui.locale))
                        .size(SMALL)
                        .color(p.text_muted),
                )
                .padding([4, 12]),
            );
        }
    } else {
        let show_detail = app.window.height >= 660.0 && warning.is_none();
        for mode in ModeChoice::ALL {
            content = content.push(radio_row(
                mode.label(ui.locale),
                (show_detail
                    || (app.mode == mode && warning.is_none() && app.window.height >= 545.0))
                    .then(|| mode.description(ui.locale)),
                app.mode == mode,
                p,
                Message::SetMode(mode),
            ));
        }
    }
    if let Some(warning) = warning {
        content = content.push(container(warning).padding([8, 12]));
    }
    content.into()
}

/// Says that the chosen mode will not work for the selected document, and what would.
fn obstacle(app: &App, ui: Ui) -> Option<Element<'_, Message>> {
    let p = ui.palette;
    let item = app.selected_item()?;
    if item.is_busy() || matches!(item.status, Status::Rejected(_)) {
        return None;
    }
    let explanation = |content: &'static str| text(content).size(SMALL).color(p.warning);
    Some(match (app.mode_obstacle(item)?, app.mode) {
        (ModeSupport::NeedsLibreOffice, mode) => column![
            explanation(if mode == ModeChoice::Visual {
                ui.tr(
                    "LibreOffice bulunamadı. Kurun veya belgeyi PDF olarak ekleyin.",
                    "LibreOffice not found. Install it or add a PDF copy.",
                )
            } else {
                ui.tr(
                    "LibreOffice bulunamadı. Kurun veya belgeyi DOCX ya da XLSX olarak ekleyin.",
                    "LibreOffice not found. Install it or add a DOCX or XLSX copy.",
                )
            }),
            label(ui.tr("Yeniden ara", "Look again"), Look::Secondary, p)
                .on_press_maybe((app.office != Office::Looking).then_some(Message::LookForOffice)),
        ]
        .spacing(8)
        .into(),
        (_, ModeChoice::Visual) => explanation(ui.tr(
            "Düz metnin sayfa görüntüsü yoktur. Düzenlenebilir veya Otomatik seçin.",
            "The selected document is plain text without page images. Choose Editable or Automatic.",
        ))
        .into(),
        _ => explanation(ui.tr(
            "Görüntüde düzenlenebilir metin yoktur. Görsel Koruma veya Otomatik seçin.",
            "The selected document is an image without editable text. Choose Visual Preservation or Automatic.",
        ))
        .into(),
    })
}

fn actions(app: &App, ui: Ui) -> Element<'_, Message> {
    let p = ui.palette;
    let step = app.queue.next_step();
    let name = match step {
        NextStep::Convert(1) | NextStep::Nothing => ui.tr("Dönüştür", "Convert").to_owned(),
        NextStep::Convert(n) => match ui.locale {
            udfora_core::Locale::Tr => format!("{n} belgeyi dönüştür"),
            udfora_core::Locale::En => format!("Convert {n} documents"),
        },
        NextStep::Repeat(_) => ui.tr("Yeniden dene", "Try again").to_owned(),
    };
    let mut content = column![].spacing(8);
    if step != NextStep::Nothing {
        if let Some(folder) = &app.preferences.output_folder {
            let folder = elide_middle(
                &folder.to_string_lossy(),
                if app.is_compact() { 48 } else { 23 },
            );
            content = content.push(
                text(format!("{}  {folder}", ui.tr("Hedef", "Save in")))
                    .size(SMALL)
                    .color(p.text_muted),
            );
        }
        content = content.push(
            label(name, Look::Primary, p)
                .width(Length::Fill)
                .on_press(Message::ConvertAll),
        );
    }
    let busy = app.queue.busy_count();
    let items = app.queue.items();
    let written = items
        .iter()
        .filter(|item| item.written_output().is_some())
        .count();
    if step == NextStep::Nothing || written > 0 {
        let all_saved = written == items.len();
        let ink = if all_saved {
            p.success
        } else if busy > 0 {
            p.text_muted
        } else {
            p.warning
        };
        content = content.push(
            text(format!(
                "{}  {written} / {}",
                ui.tr("Kaydedilen UDF", "UDF files saved"),
                items.len()
            ))
            .size(BODY)
            .color(ink),
        );
    }
    if busy > 0 {
        let running = app.queue.converting_count();
        content = content.push(
            row![
                text(format!(
                    "{running} {}, {} {}",
                    ui.tr("dönüştürülüyor", "converting"),
                    busy - running,
                    ui.tr("sırada", "waiting")
                ))
                .size(SMALL)
                .color(p.text_muted),
                Space::new().width(Length::Fill),
                label(ui.tr("Tümünü durdur", "Stop all"), Look::Secondary, p)
                    .on_press(Message::CancelAll),
            ]
            .align_y(Alignment::Center),
        );
    }
    content.into()
}
