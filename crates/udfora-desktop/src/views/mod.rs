//! Everything on screen. Views read the application state and never change it.

mod detail;
mod findings;
mod settings;
mod sidebar;

use iced::widget::{Space, column, container, row, scrollable, stack, text};
use iced::{Alignment, Border, Color, Element, Length, Padding, Theme};
use udfora_core::Locale;

use crate::app::{App, Message, Office};
use crate::controls::{Look, hairline, label, ledger_heading, segments, vertical_hairline};
use crate::text::tr;
use crate::theme::{BODY, DISPLAY, LEAD, Palette, SMALL, TITLE};

const HEADER_HEIGHT: f32 = 56.0;

/// The two things almost every piece of the interface needs.
#[derive(Clone, Copy)]
struct Ui {
    palette: Palette,
    locale: Locale,
}

impl Ui {
    fn tr<'a>(self, turkish: &'a str, english: &'a str) -> &'a str {
        tr(self.locale, turkish, english)
    }
}

pub fn view(app: &App) -> Element<'_, Message> {
    let ui = Ui {
        palette: app.palette(),
        locale: app.preferences.locale,
    };
    let content = if app.show_settings {
        settings::view(app, ui)
    } else if app.queue.items().is_empty() {
        welcome(app, ui)
    } else if app.is_compact() {
        if app.show_documents {
            sidebar::view(app, ui)
        } else {
            detail::view(app, ui)
        }
    } else {
        row![
            sidebar::view(app, ui),
            vertical_hairline(ui.palette),
            detail::view(app, ui),
        ]
        .into()
    };
    let page = container(column![
        header(app, ui),
        hairline(ui.palette),
        container(content).height(Length::Fill),
    ])
    .width(Length::Fill)
    .height(Length::Fill)
    .style(ui.palette.area(ui.palette.canvas));

    let mut layers = stack![page];
    if app.is_closing() {
        layers = layers.push(veil(
            ui,
            ui.tr("Kapatılıyor", "Closing"),
            ui.tr(
                "Çalışan dönüştürmeler durduruluyor ve geçici dosyalar siliniyor.",
                "Stopping running conversions and deleting temporary files.",
            ),
        ));
    } else if app.is_drop_target() {
        layers = layers.push(veil(
            ui,
            ui.tr("Listeye eklemek için bırakın", "Drop to add to the list"),
            ui.tr(
                "Belgeler yalnız okunur, değiştirilmez.",
                "Documents are only read, never changed.",
            ),
        ));
    }
    layers.into()
}

fn header(app: &App, ui: Ui) -> Element<'_, Message> {
    let p = ui.palette;
    let languages = segments(
        [(Locale::Tr, "TR"), (Locale::En, "EN")],
        app.preferences.locale,
        p,
        Message::SetLocale,
    );
    let settings = if app.show_settings {
        label(
            ui.tr("Ayarları kapat", "Close settings"),
            Look::Secondary,
            p,
        )
        .on_press(Message::ShowSettings(false))
    } else {
        label(
            if app.settings_warning.is_some() {
                ui.tr("Ayarları denetle", "Check settings")
            } else {
                ui.tr("Ayarlar", "Settings")
            },
            Look::Secondary,
            p,
        )
        .on_press(Message::ShowSettings(true))
    };
    let mut bar = row![text("Udfora").size(TITLE)];
    if !app.show_settings && app.is_compact() && app.selected.is_some() {
        bar = bar.push(segments(
            [
                (true, ui.tr("Belgeler", "Documents")),
                (false, ui.tr("Önizleme", "Preview")),
            ],
            app.show_documents,
            p,
            Message::ShowDocuments,
        ));
    }
    let busy = app.queue.busy_count();
    bar = bar.push(Space::new().width(Length::Fill));
    if busy > 0 && (app.show_settings || (app.is_compact() && !app.show_documents)) {
        bar = bar.push(
            label(
                format!("{} ({busy})", ui.tr("Durdur", "Stop")),
                Look::Secondary,
                p,
            )
            .on_press(Message::CancelAll),
        );
    }
    if app.window.width >= 760.0 || app.show_settings || busy == 0 {
        bar = bar.push(languages);
    }
    container(
        bar.push(settings)
            .spacing(if app.is_compact() { 8 } else { 16 })
            .align_y(Alignment::Center),
    )
    .height(HEADER_HEIGHT)
    .padding([0, 24])
    .align_y(Alignment::Center)
    .style(p.area(p.surface))
    .into()
}

fn welcome(app: &App, ui: Ui) -> Element<'_, Message> {
    let p = ui.palette;
    let shortcut = if cfg!(target_os = "macos") {
        "⌘O"
    } else {
        "Ctrl+O"
    };
    let formats = |name: &'static str, list: &'static str| {
        row![
            text(name).size(BODY).width(176),
            text(list).size(BODY).color(p.text_muted),
        ]
        .spacing(16)
    };
    let mut ledger = column![
        ledger_heading(ui.tr("Açılabilen belgeler", "Documents it can open"), "", p),
        formats(
            ui.tr("Yazı belgesi", "Text document"),
            "DOCX, DOC, ODT, RTF, TXT, HTML, Pages",
        ),
        formats(ui.tr("Hesap tablosu", "Spreadsheet"), "XLSX, XLS, ODS"),
        formats(
            ui.tr("Sayfa ve görüntü", "Page or image"),
            if cfg!(feature = "heic") {
                "PDF, PNG, JPEG, TIFF, BMP, WebP, HEIC/HEIF"
            } else {
                "PDF, PNG, JPEG, TIFF, BMP, WebP"
            },
        ),
    ]
    .spacing(10);
    if app.office == Office::Missing {
        ledger = ledger.push(
            text(ui.tr(
                "DOC ve XLS, bu bilgisayarda LibreOffice kuruluysa açılır. LibreOffice bulunamadı.",
                "DOC and XLS open if LibreOffice is installed on this computer. It was not found.",
            ))
            .size(SMALL)
            .color(p.warning),
        );
    }
    let choose = if app.can_drop {
        ui.tr(
            "Dosyaları pencereye bırakın ya da seçin.",
            "Drop files here or choose them.",
        )
    } else {
        ui.tr(
            "Bir veya daha fazla dosya seçin.",
            "Choose one or more files.",
        )
    };
    let save = if app.preferences.output_folder.is_some() {
        ui.tr(
            "Udfora özgün belgeyi korur ve UDF’yi seçtiğiniz klasöre kaydeder.",
            "Udfora keeps the original and saves the UDF in your chosen folder.",
        )
    } else {
        ui.tr(
            "Udfora özgün belgeyi korur ve UDF’yi yanına kaydeder.",
            "Udfora keeps the original and saves the UDF beside it.",
        )
    };
    let content = column![
        text(ui.tr(
            "Belgeyi UYAP'ın UDF biçimine dönüştürün",
            "Convert a document to UYAP's UDF format",
        ))
        .size(DISPLAY),
        text(format!("{choose} {save}"))
        .size(LEAD)
        .color(p.text_muted),
        row![
            label(ui.tr("Belge seç", "Choose documents"), Look::Primary, p)
                .on_press(Message::PickFiles),
            text(shortcut).size(BODY).color(p.text_muted),
        ]
        .spacing(16)
        .align_y(Alignment::Center),
        Space::new().height(if app.window.height < 570.0 { 0 } else { 16 }),
        ledger,
        Space::new().height(8),
        text(ui.tr(
            "Dönüştürme bu bilgisayarda yapılır. Udfora internete bağlanmaz ve belge göndermez.",
            "Conversion happens on this computer. Udfora does not go online and sends no documents.",
        ))
        .size(SMALL)
        .color(p.text_muted),
    ]
    .spacing(if app.window.height < 570.0 { 10 } else { 16 })
    .max_width(600);
    let page = container(content)
        .center(Length::Fill)
        .padding(if app.is_compact() { 20 } else { 32 });
    if app.window.height < 600.0 || app.is_compact() {
        scrollable(page.height(Length::Shrink))
            .id("welcome")
            .height(Length::Fill)
            .into()
    } else {
        page.into()
    }
}

/// Covers the window while it cannot be used, or while files hover over it.
fn veil<'a>(ui: Ui, title: &'a str, explanation: &'a str) -> Element<'a, Message> {
    let p = ui.palette;
    let card = container(
        column![
            text(title).size(TITLE),
            text(explanation).size(BODY).color(p.text_muted),
        ]
        .spacing(8)
        .align_x(Alignment::Center),
    )
    .padding(32)
    .style(move |_: &Theme| container::Style {
        text_color: Some(p.text),
        background: Some(p.surface.into()),
        border: Border {
            color: p.accent,
            width: 2.0,
            radius: 0.0.into(),
        },
        ..container::Style::default()
    });
    iced::widget::opaque(
        container(card)
            .center(Length::Fill)
            .style(move |_: &Theme| container::Style {
                background: Some(
                    Color {
                        a: 0.85,
                        ..p.canvas
                    }
                    .into(),
                ),
                ..container::Style::default()
            }),
    )
}

/// A bordered message with an optional row of actions.
fn message_box<'a>(
    ui: Ui,
    ink: Color,
    title: impl text::IntoFragment<'a>,
    body: impl text::IntoFragment<'a>,
    detail: Option<String>,
    actions: Vec<Element<'a, Message>>,
) -> Element<'a, Message> {
    let p = ui.palette;
    let mut content = column![
        text(title).size(LEAD).color(ink),
        text(body).size(BODY).color(p.text),
    ]
    .spacing(6);
    if let Some(detail) = detail {
        content = content.push(
            text(format!(
                "{}: {detail}",
                ui.tr("Teknik ayrıntı", "Technical detail")
            ))
            .size(SMALL)
            .color(p.text_muted),
        );
    }
    if !actions.is_empty() {
        content = content.push(
            container(row(actions).spacing(8).wrap().vertical_spacing(8))
                .padding(Padding::default().top(6)),
        );
    }
    container(content)
        .width(Length::Fill)
        .padding(16)
        .style(move |_: &Theme| container::Style {
            text_color: Some(p.text),
            background: Some(p.surface.into()),
            border: Border {
                color: ink,
                width: 1.0,
                radius: 0.0.into(),
            },
            ..container::Style::default()
        })
        .into()
}
