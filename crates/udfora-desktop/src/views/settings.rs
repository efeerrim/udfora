//! Desktop preferences and explicit, per-user file manager actions.

use iced::widget::{column, container, row, scrollable, text};
use iced::{Alignment, Element, Length};
use udfora_convert::ExternalRendererKind;
use udfora_core::Locale;

use super::Ui;
use crate::app::{App, Message, Office, SettingsWarning};
use crate::controls::{Look, hairline, label, segments};
use crate::integration::MenuStatus;
use crate::preferences::DPI_CHOICES;
use crate::text::ModeChoice;
use crate::theme::{BODY, SMALL, TITLE, ThemePreference};

pub fn view(app: &App, ui: Ui) -> Element<'_, Message> {
    let p = ui.palette;
    let prefs = &app.preferences;
    let theme_name = |theme| match theme {
        ThemePreference::System => ui.tr("Sistem", "System"),
        ThemePreference::Light => ui.tr("Açık", "Light"),
        ThemePreference::Dark => ui.tr("Koyu", "Dark"),
    };
    let mut content = column![text(ui.tr("Ayarlar", "Settings")).size(TITLE)];
    if let Some(warning) = app.settings_warning {
        let (explanation, action) = match warning {
            SettingsWarning::Load => (
                ui.tr(
                    "Ayarlar okunamadı. Udfora varsayılanlarla açıldı. Bir tercihi değiştirirseniz yeni ayarlar kaydedilir.",
                    "Udfora could not read the settings and opened with defaults. Changing a preference saves new settings.",
                ),
                ui.tr("Varsayılanları kaydet", "Save defaults"),
            ),
            SettingsWarning::Save => (
                ui.tr(
                    "Bu ayarlar yalnız bu pencerede geçerli. Kaydetmek için kullanıcı klasörünün yazma izinlerini kontrol edin.",
                    "These changes apply to this window only. Check write access to your user folder before saving again.",
                ),
                ui.tr("Yeniden kaydet", "Retry save"),
            ),
        };
        content = content.push(
            column![
                text(explanation).size(BODY).color(p.warning),
                label(action, Look::Secondary, p).on_press(Message::RetrySave)
            ]
            .spacing(8),
        );
    }

    let option = |name, explanation, choice| option(app, ui, name, explanation, choice);
    let content = content
        .push(option(
            ui.tr("Dil", "Language"),
            ui.tr("Arayüz ve bulgular", "Interface and findings"),
            segments(
                [(Locale::Tr, "Türkçe"), (Locale::En, "English")],
                prefs.locale,
                p,
                Message::SetLocale,
            ),
        ))
        .push(option(
            ui.tr("Görünüm", "Appearance"),
            ui.tr(
                "Sistem seçeneği masaüstünüzdeki değişiklikleri izler.",
                "System follows changes to your desktop appearance.",
            ),
            segments(
                ThemePreference::ALL.map(|theme| (theme, theme_name(theme))),
                prefs.theme,
                p,
                Message::SetTheme,
            ),
        ))
        .push(hairline(p))
        .push(option(
            ui.tr("Varsayılan biçim", "Default mode"),
            ui.tr(
                "Uygulama açıldığında seçilir. Açık belge listenizin seçimi değişmez.",
                "Selected at startup. Your current document list keeps its mode.",
            ),
            segments(
                ModeChoice::ALL.map(|mode| (mode, mode.label(ui.locale))),
                prefs.default_mode,
                p,
                Message::SetDefaultMode,
            ),
        ))
        .push(folder(app, ui))
        .push(option(
            ui.tr("Aynı adda bir UDF varsa", "If the UDF name is taken"),
            ui.tr(
                "Mevcut dosya korunur. İsterseniz yeni dosyalar (2), (3) diye numaralanır.",
                "The existing file stays intact. New files can be numbered (2), (3) and so on.",
            ),
            segments(
                [(false, ui.tr("Sor", "Ask")), (true, ui.tr("Numaralandır", "Number copies"))],
                prefs.number_copies,
                p,
                Message::SetNumberCopies,
            ),
        ))
        .push(option(
            ui.tr("Görsel kalite", "Image quality"),
            ui.tr(
                "Görsel Koruma için çözünürlük üst sınırı. Uzun belgelerdeki değişiklikleri bulgulardan kontrol edin.",
                "Maximum resolution for Visual Preservation. Check the findings for changes on long documents.",
            ),
            segments(
                DPI_CHOICES.map(|dpi| (dpi, match dpi {
                    150 => "150 DPI",
                    200 => "200 DPI",
                    _ => "300 DPI",
                })),
                prefs.dpi,
                p,
                Message::SetDpi,
            ),
        ))
        .push(option(
            ui.tr("Aynı anda dönüştürülen belge", "Concurrent conversions"),
            ui.tr(
                "Büyük belgelerde bellek kullanımını azaltmak için 1 seçin. Çalışan işlemler tamamlanır.",
                "Choose 1 to reduce memory use for large documents. Running jobs finish normally.",
            ),
            segments([(1, "1"), (2, "2")], prefs.parallelism, p, Message::SetParallelism),
        ))
        .push(hairline(p))
        .push(context_menu(app, ui))
        .push(office(app, ui))
        .push(hairline(p))
        .push(shortcuts(ui))
        .push(column![
            text(ui.tr("Gizlilik", "Privacy")).size(BODY),
            text(ui.tr(
                "Udfora belgeleri bu bilgisayarda işler. Belge içeriğini veya geçmişini ayarlara yazmaz. Tercihler ve seçtiğiniz çıktı klasörü bu kullanıcı hesabında saklanır.",
                "Udfora processes files locally. Settings contain no document content or history. Preferences and your chosen output folder are saved for this user account.",
            ))
            .size(SMALL).color(p.text_muted)
        ].spacing(4))
        .push(version(ui))
        .spacing(20)
        .max_width(736);
    scrollable(
        container(content)
            .center_x(Length::Fill)
            .padding(if app.is_compact() { 20 } else { 32 }),
    )
    .id("settings")
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn option<'a>(
    app: &App,
    ui: Ui,
    name: &'a str,
    explanation: &'a str,
    choice: Element<'a, Message>,
) -> Element<'a, Message> {
    let label = column![
        text(name).size(BODY),
        text(explanation).size(SMALL).color(ui.palette.text_muted),
    ]
    .spacing(4)
    .width(Length::Fill);
    if app.window.width < 780.0 {
        column![label, choice].spacing(8).into()
    } else {
        row![label, choice]
            .spacing(32)
            .align_y(Alignment::Center)
            .into()
    }
}

fn folder(app: &App, ui: Ui) -> Element<'_, Message> {
    let p = ui.palette;
    let path = app.preferences.output_folder.as_ref();
    let mut controls = row![
        label(
            if app.checking_folder {
                ui.tr("Kontrol ediliyor…", "Checking…")
            } else {
                ui.tr("Klasör seç…", "Choose folder…")
            },
            Look::Secondary,
            p
        )
        .on_press_maybe((!app.checking_folder).then_some(Message::PickFolder))
    ]
    .spacing(8);
    if path.is_some() {
        controls = controls.push(
            label(
                ui.tr("Kaynağın yanına", "Beside source"),
                Look::Secondary,
                p,
            )
            .on_press_maybe((!app.checking_folder).then_some(Message::BesideSource)),
        );
    }
    let mut section = column![option(
        app,
        ui,
        ui.tr("Çıktı klasörü", "Output folder"),
        if path.is_some() {
            ui.tr(
                "Yeni dönüşümler aşağıdaki klasöre kaydedilir.",
                "New conversions use the folder below.",
            )
        } else {
            ui.tr(
                "Her UDF kaynak belgenin yanına kaydedilir.",
                "Each UDF is saved beside its source document.",
            )
        },
        controls.into(),
    )]
    .spacing(8);
    if let Some(path) = path {
        let name = path.to_string_lossy();
        #[cfg(windows)]
        let name = name.trim_start_matches(r"\\?\");
        section = section.push(
            text(name.to_string())
                .size(BODY)
                .wrapping(text::Wrapping::WordOrGlyph),
        );
    }
    if app.folder_error {
        section = section.push(text(ui.tr(
            "Klasör kullanılamıyor. Seçim değişmedi. Erişebildiğiniz yerel bir klasör seçin.",
            "That folder is unavailable. Your selection is unchanged. Choose a local folder you can access.",
        )).size(SMALL).color(p.error));
    }
    section.into()
}

fn office(app: &App, ui: Ui) -> Element<'_, Message> {
    let p = ui.palette;
    let (state, ink) = match app.office {
        Office::Found(status) => {
            let name = match status.kind {
                ExternalRendererKind::NativeBinary => ui.tr("Kurulu", "Installed"),
                ExternalRendererKind::FlatpakApp => "Flatpak",
                ExternalRendererKind::SnapPackage => "Snap",
            };
            (format!("{name}. {}", status.containment.description(ui.locale)),
                if status.containment.is_kernel_enforced() { p.text } else { p.warning })
        }
        Office::Missing => (ui.tr(
            "LibreOffice bulunamadı. Kurduktan sonra yeniden arayın veya belgenizi PDF olarak ekleyin.",
            "LibreOffice was not found. Check again after installation or add a PDF copy of your document.",
        ).to_owned(), p.warning),
        Office::Unknown | Office::Looking => (ui.tr("Aranıyor…", "Checking…").to_owned(), p.text_muted),
        Office::Unavailable => (ui.tr(
            "Durum belirlenemedi. Yeniden arayın.",
            "Could not check the installation. Try again.",
        ).to_owned(), p.warning),
    };
    column![
        option(
            app,
            ui,
            "LibreOffice",
            ui.tr(
                "DOC ve XLS dosyalarını açmak ve Office sayfalarını görüntülemek için kullanılır.",
                "Used to read DOC and XLS and render Office pages.",
            ),
            label(ui.tr("Yeniden ara", "Check again"), Look::Secondary, p)
                .on_press_maybe((app.office != Office::Looking).then_some(Message::LookForOffice))
                .into(),
        ),
        text(state).size(SMALL).color(ink)
    ]
    .spacing(8)
    .into()
}

fn context_menu(app: &App, ui: Ui) -> Element<'_, Message> {
    let p = ui.palette;
    let controls = if app.menus == MenuStatus::ConfirmRemoval {
        row![
            label(
                ui.tr("Kaldırmayı onayla", "Confirm removal"),
                Look::Secondary,
                p
            )
            .on_press(Message::RemoveMenu),
            label(ui.tr("Vazgeç", "Cancel"), Look::Secondary, p)
                .on_press(Message::AskRemoveMenu(false))
        ]
    } else {
        let active = app.menus != MenuStatus::Working;
        row![
            label(ui.tr("Ekle", "Install"), Look::Secondary, p)
                .on_press_maybe(active.then_some(Message::InstallMenu)),
            label(ui.tr("Kaldır", "Remove"), Look::Secondary, p)
                .on_press_maybe(active.then_some(Message::AskRemoveMenu(true)))
        ]
    }
    .spacing(8);
    let mut section = column![option(
        app, ui, ui.tr("Sağ tıklama menüsü", "Context menu"),
        ui.tr(
            "Bu kullanıcı için iki komut ekler. Her zaman Otomatik kullanır ve UDF’yi kaynağın yanına yazar. Dili güncellemek için yeniden ekleyin.",
            "Adds two actions for this user. They always use Automatic and save beside the source. Install again to update the language.",
        ),
        controls.into(),
    )].spacing(8);
    let (status, ink) = match app.menus {
        MenuStatus::Idle => return section.into(),
        MenuStatus::Working => (ui.tr("Menü güncelleniyor…", "Updating the menu…"), p.text_muted),
        MenuStatus::ConfirmRemoval => (ui.tr(
            "Udfora komutlarını bu kullanıcının menüsünden kaldırmak istiyor musunuz?",
            "Remove the Udfora actions from this user’s context menu?",
        ), p.warning),
        MenuStatus::Installed(locale) if locale != ui.locale => (ui.tr(
            "Menü önceki dilde eklendi. Seçili dili uygulamak için yeniden ekleyin.",
            "The menu was installed in the previous language. Install again to use the current language.",
        ), p.text),
        MenuStatus::Installed(_) => (ui.tr(
            "Komutlar eklendi. Görünmüyorsa dosya yöneticisini yeniden açın.",
            "Actions installed. Reopen your file manager if they do not appear.",
        ), p.success),
        MenuStatus::Removed => (ui.tr("Udfora komutları kaldırıldı.", "Udfora actions removed."), p.success),
        MenuStatus::MissingCli => (ui.tr(
            "Udfora dönüştürücüsü doğrulanamadı. Masaüstü uygulamasını ve dönüştürücüyü aynı kurulum paketinden yükleyin.",
            "Could not verify the Udfora converter. Install the desktop app and converter from the same package.",
        ), p.error),
        MenuStatus::Unsupported => (ui.tr(
            "Bu sistemde kullanıcı menüsü bulunamadı. Dosyaları Udfora içinden seçebilirsiniz.",
            "No user menu was found on this system. Choose files from Udfora instead.",
        ), p.warning),
        MenuStatus::ForeignFile => (ui.tr(
            "Aynı adda başka bir öğe var. Udfora bu öğeyi korudu. Menü kayıtlarını kontrol edin.",
            "An unrelated entry has the same name. Udfora kept it. Check the menu entries.",
        ), p.warning),
        MenuStatus::Failed => (ui.tr(
            "Menü değişikliği tamamlanamadı. Kullanıcı klasörünün yazma izinlerini kontrol edip yeniden deneyin.",
            "Could not finish updating the menu. Check write permissions for the user folder and try again.",
        ), p.error),
    };
    section = section.push(text(status).size(SMALL).color(ink));
    section.into()
}

fn version(ui: Ui) -> Element<'static, Message> {
    column![
        text(concat!("Udfora ", env!("CARGO_PKG_VERSION"))).size(BODY),
        text(ui.tr(
            "© 2026-2027 Efe · Udfora’yı GPL-3.0-or-later koşullarıyla paylaşabilirsiniz. Garanti verilmez. Lisans ve bileşenler için LICENSE ve THIRD-PARTY-NOTICES.md dosyalarına bakın. UYAP’tan bağımsızdır.",
            "© 2026-2027 Efe · You may redistribute Udfora under GPL-3.0-or-later. No warranty. See LICENSE and THIRD-PARTY-NOTICES.md for terms and components. Independent of UYAP.",
        ))
        .size(SMALL)
        .color(ui.palette.text_muted),
    ]
    .spacing(4)
    .into()
}

fn shortcuts(ui: Ui) -> Element<'static, Message> {
    let command = if cfg!(target_os = "macos") {
        "⌘"
    } else {
        "Ctrl"
    };
    let hints = [
        ("O", ui.tr("Belge seç", "Choose documents")),
        ("Enter", ui.tr("Dönüştür", "Convert")),
        (".", ui.tr("Tümünü durdur", "Stop all")),
        (",", ui.tr("Ayarlar", "Settings")),
        ("Shift+O", ui.tr("UDF’yi aç", "Open UDF")),
        ("Shift+F", ui.tr("Klasörü aç", "Open folder")),
        ("PgUp/PgDn", ui.tr("Bulguları kaydır", "Scroll findings")),
    ];
    let actions = hints.map(|(key, name)| {
        text(format!("{name}  {command}+{key}"))
            .size(SMALL)
            .color(ui.palette.text_muted)
            .into()
    });
    column![
        text(ui.tr("Klavye kısayolları", "Keyboard shortcuts")).size(BODY),
        row(actions).spacing(20).wrap().vertical_spacing(4),
    ]
    .spacing(6)
    .into()
}
