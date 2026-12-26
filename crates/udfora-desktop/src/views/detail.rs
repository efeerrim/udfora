//! The selected document: its state, its pages and the controls to move through them.

use iced::widget::{Space, column, container, row, scrollable, text, text_input};
use iced::{Alignment, Color, Element, Length, Padding};
use udfora_convert::{ModeSupport, format_capabilities};
use udfora_core::{DiagnosticSeverity, Locale, SourceFormat};
use udfora_render::PageComparison;

use super::{Ui, findings, message_box};
use crate::app::{App, FINDINGS_WIDTH, Message, Office, Open, expected_format};
use crate::controls::{Look, hairline, label, segments, vertical_hairline};
use crate::jobs::OutlineEntry;
use crate::preview::page_view::{PageView, PaneColors};
use crate::preview::{OfficeRender, Panes, Side, SideState, Zoom};
use crate::queue::{Item, Status};
use crate::text::{Failure, FailureKind, ModeChoice, elide_middle, file_size};
use crate::theme::{BODY, SMALL, TITLE, mix};

/// Room for two lines, so both panes start at the same height.
const PANE_HEADING_HEIGHT: f32 = 52.0;

pub fn view(app: &App, ui: Ui) -> Element<'_, Message> {
    let Some(item) = app.selected_item() else {
        return Space::new().width(Length::Fill).into();
    };
    let p = ui.palette;
    let mut content = column![title(app, ui, item)];
    if let Some(notice) = &app.notice {
        content = content.push(boxed(message_box(
            ui,
            p.error,
            notice.title(ui.locale),
            notice.advice(ui.locale),
            None,
            vec![
                label(ui.tr("Tamam", "OK"), Look::Secondary, p)
                    .on_press(Message::DismissNotice)
                    .into(),
            ],
        )));
    }
    if let Some(problem) = problem(ui, item) {
        content = content.push(boxed(problem));
    }
    if matches!(item.status, Status::Rejected(_)) {
        return scrollable(content)
            .id("rejected")
            .height(Length::Fill)
            .into();
    }

    let narrow_findings = app.findings_replace_preview();
    if !narrow_findings {
        content = content.push(toolbar(app, ui));
    }
    content = content.push(hairline(p));
    if !app.findings_visible()
        && let Some(strip) = findings_strip(ui, item)
    {
        content = content.push(strip);
    }
    let body: Element<'_, Message> = if narrow_findings {
        findings::view(app, ui, item)
    } else if app.findings_visible() {
        row![
            pages(app, ui, item),
            vertical_hairline(p),
            container(findings::view(app, ui, item)).width(FINDINGS_WIDTH),
        ]
        .into()
    } else {
        pages(app, ui, item)
    };
    content
        .push(container(body).height(Length::Fill))
        .height(Length::Fill)
        .into()
}

fn boxed(content: Element<'_, Message>) -> Element<'_, Message> {
    container(content)
        .padding(Padding::from([0, 24]).bottom(16))
        .into()
}

fn title<'a>(app: &App, ui: Ui, item: &'a Item) -> Element<'a, Message> {
    let p = ui.palette;
    let mut facts = Vec::new();
    if let Some(format) = expected_format(item) {
        facts.push(format.display_name().to_owned());
    }
    if item.bytes > 0 {
        facts.push(file_size(ui.locale, item.bytes));
    }
    if let Status::Completed(report) = &item.status
        && let Some(output) = report.output.as_ref().and_then(|o| o.path.file_name())
    {
        facts.push(format!(
            "{} {}, {}",
            ui.tr("Çıktı:", "Output:"),
            elide_middle(&output.to_string_lossy(), 48),
            file_size(ui.locale, report.output_bytes)
        ));
    }
    // Reserve room for the action buttons. The output name and byte count use the full row.
    let actions = if item.written_output().is_some() {
        348.0
    } else {
        160.0
    };
    let room = (app.detail_width() - 48.0 - actions).max(160.0) / 12.0;
    let mut line = row![
        text(elide_middle(&item.name, room as usize))
            .size(TITLE)
            .color(p.text)
            .width(Length::Fill),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    if item.written_output().is_some() {
        let open = |kind, title| {
            label(
                if app.opening == Some(kind) {
                    ui.tr("Açılıyor…", "Opening…")
                } else {
                    title
                },
                Look::Secondary,
                p,
            )
            .on_press_maybe(app.opening.is_none().then_some(Message::OpenOutput(kind)))
        };
        line = line
            .push(open(Open::Udf, ui.tr("UDF’yi aç", "Open UDF")))
            .push(open(Open::Folder, ui.tr("Klasörü aç", "Open folder")));
    }
    if !matches!(item.status, Status::Rejected(_)) {
        line = line.push(
            label(
                if app.findings_visible() {
                    ui.tr("Bulguları gizle", "Hide findings")
                } else {
                    ui.tr("Bulguları göster", "Show findings")
                },
                Look::Secondary,
                p,
            )
            .on_press(Message::ShowFindings(!app.findings_visible())),
        );
    }
    let mut heading = column![line].spacing(4);
    if !facts.is_empty() {
        heading = heading.push(text(facts.join("  ·  ")).size(SMALL).color(p.text_muted));
    }
    container(heading).padding([12, 24]).into()
}

/// What went wrong with the document and what can be done about it.
fn problem<'a>(ui: Ui, item: &'a Item) -> Option<Element<'a, Message>> {
    let p = ui.palette;
    let retry = |mode: ModeChoice, name: &'a str| -> Element<'a, Message> {
        label(name, Look::Secondary, p)
            .on_press(Message::Convert { id: item.id, mode })
            .into()
    };
    let visual_retry = || {
        retry(
            ModeChoice::Visual,
            ui.tr(
                "Görsel Koruma ile dönüştür",
                "Convert with Visual Preservation",
            ),
        )
    };
    match &item.status {
        Status::Rejected(failure) => Some(failure_box(ui, failure, Vec::new())),
        Status::Failed(failure) => {
            let actions = match failure.kind {
                FailureKind::OutputExists => vec![
                    label(
                        ui.tr("Yeni adla dönüştür", "Convert under a new name"),
                        Look::Secondary,
                        p,
                    )
                    .on_press(Message::RetryWithNewName(item.id))
                    .into(),
                ],
                FailureKind::WriteDenied
                | FailureKind::OutputFolder
                | FailureKind::NameExhausted => vec![
                    label(ui.tr("Ayarları aç", "Open settings"), Look::Secondary, p)
                        .on_press(Message::ShowSettings(true))
                        .into(),
                ],
                FailureKind::NeedsTextLayer => vec![visual_retry()],
                FailureKind::OfficeFailed | FailureKind::OfficeMissing
                    if expected_format(item).is_some_and(|format| {
                        format_capabilities(format).editable == ModeSupport::Native
                    }) =>
                {
                    vec![retry(
                        ModeChoice::Editable,
                        ui.tr("Düzenlenebilir olarak dönüştür", "Convert as Editable"),
                    )]
                }
                _ => Vec::new(),
            };
            Some(failure_box(ui, failure, actions))
        }
        Status::Refused(report) => {
            let actions = if report.mode == udfora_core::ConversionMode::Editable
                && format_capabilities(report.format).visual != ModeSupport::Unsupported
            {
                vec![visual_retry()]
            } else {
                Vec::new()
            };
            Some(message_box(
                ui,
                p.error,
                ui.tr(
                    "Sonuç doğrulamadan geçmedi, dosya yazılmadı",
                    "The result did not pass validation, no file was written",
                ),
                ui.tr(
                    "Eksik ya da hatalı bir UDF üretmek yerine Udfora durdu. Nedenleri bulgularda.",
                    "Udfora stopped instead of writing an incomplete or wrong UDF. The findings list the reasons.",
                ),
                None,
                actions,
            ))
        }
        _ => None,
    }
}

fn failure_box<'a>(
    ui: Ui,
    failure: &'a Failure,
    actions: Vec<Element<'a, Message>>,
) -> Element<'a, Message> {
    message_box(
        ui,
        ui.palette.error,
        failure.title(ui.locale),
        failure.advice(ui.locale),
        failure.technical.clone(),
        actions,
    )
}

fn toolbar(app: &App, ui: Ui) -> Element<'_, Message> {
    let p = ui.palette;
    let preview = &app.preview;
    let panes = segments(
        [
            (Panes::Source, ui.tr("Kaynak", "Source")),
            (Panes::Output, "UDF"),
            (Panes::Both, ui.tr("Yan yana", "Side by side")),
        ],
        preview.panes(),
        p,
        Message::SetPanes,
    );

    let (page, count) = (preview.page(), preview.page_count());
    let back = page > 0;
    let forward = page + 1 < count;
    let shown_page = match &app.typed_page {
        Some(typed) => typed.clone(),
        None if count == 0 => String::new(),
        None => (page + 1).to_string(),
    };
    let mut field = text_input("0", &shown_page)
        .size(BODY)
        .width(56)
        .padding([7, 8])
        .style(p.input());
    if count > 0 {
        field = field
            .on_input(Message::PageTyped)
            .on_submit(Message::PageEntered);
    }
    let turn = |name: &'static str, enabled: bool, message: Message| {
        label(name, Look::Secondary, p).on_press_maybe(enabled.then_some(message))
    };
    let long_navigation = app.detail_width() >= 750.0;
    let navigation = row![
        long_navigation.then(|| turn(ui.tr("İlk", "First"), back, Message::GoToPage(0))),
        turn(
            ui.tr("Önceki", "Previous"),
            back,
            Message::TurnPage { forward: false }
        ),
        text(ui.tr("Sayfa", "Page")).size(SMALL).color(p.text_muted),
        field,
        text(format!("/ {count}")).size(BODY).color(p.text_muted),
        turn(
            ui.tr("Sonraki", "Next"),
            forward,
            Message::TurnPage { forward: true }
        ),
        long_navigation.then(|| turn(ui.tr("Son", "Last"), forward, Message::GoToPage(usize::MAX))),
    ]
    .spacing(4)
    .align_y(Alignment::Center);

    let fits = |zoom: Zoom, name: &'static str| {
        let look = Look::Segment {
            selected: preview.zoom() == zoom,
        };
        label(name, look, p).on_press_maybe((count > 0).then_some(Message::SetZoom(zoom)))
    };
    let zoom = row![
        fits(Zoom::FitWidth, ui.tr("Genişlik", "Width")),
        fits(Zoom::FitPage, ui.tr("Tüm sayfa", "Whole page")),
        turn(
            ui.tr("Uzaklaştır", "Zoom out"),
            count > 0 && preview.next_zoom(false).is_some(),
            Message::StepZoom { larger: false }
        ),
        container(
            text(crate::text::percent(
                ui.locale,
                f64::from(preview.zoom_percent()),
                0
            ))
            .size(BODY)
        )
        .center_x(48),
        turn(
            ui.tr("Yaklaştır", "Zoom in"),
            count > 0 && preview.next_zoom(true).is_some(),
            Message::StepZoom { larger: true }
        ),
    ]
    .spacing(4)
    .align_y(Alignment::Center);

    let mut tools = row![];
    if app.selected_item().and_then(Item::written_output).is_some() {
        tools = tools.push(panes);
    }
    if count > 1 {
        tools = tools.push(navigation);
    }
    if count > 0 || preview.is_opening() {
        tools = tools.push(zoom);
    }
    container(
        tools
            .spacing(16)
            .align_y(Alignment::Center)
            .wrap()
            .vertical_spacing(8),
    )
    .padding(Padding::from([0, 24]).bottom(12))
    .into()
}

/// Keeps serious findings next to the page while the list itself is hidden.
fn findings_strip(ui: Ui, item: &Item) -> Option<Element<'_, Message>> {
    let p = ui.palette;
    let report = item.report()?;
    let of = |severity| {
        let mut matching = report
            .diagnostics
            .iter()
            .filter(move |d| d.severity == severity);
        (matching.clone().count(), matching.next())
    };
    let (errors, first_error) = of(DiagnosticSeverity::Error);
    let (warnings, first_warning) = of(DiagnosticSeverity::Warning);
    let diagnostic = first_error.or(first_warning)?;
    let message = if errors == 0 && report.mode == udfora_core::ConversionMode::VisualPreservation {
        ui.tr(
            "Bu UDF’deki metin aranamaz veya düzenlenemez.",
            "Text in this UDF cannot be searched or edited.",
        )
    } else {
        diagnostic.message(ui.locale)
    };
    let ink = if errors > 0 { p.error } else { p.warning };
    let mut counts = Vec::new();
    if errors > 0 {
        counts.push(format!(
            "{errors} {}",
            ui.tr("hata", if errors == 1 { "error" } else { "errors" })
        ));
    }
    if warnings > 0 {
        counts.push(format!(
            "{warnings} {}",
            ui.tr("uyarı", if warnings == 1 { "warning" } else { "warnings" })
        ));
    }
    Some(
        container(
            row![
                text(counts.join(", ")).size(BODY).color(ink),
                text(message).size(BODY).color(p.text).width(Length::Fill),
            ]
            .spacing(12),
        )
        .padding([8, 24])
        .width(Length::Fill)
        .style(p.area(p.surface))
        .into(),
    )
}

fn pages<'a>(app: &'a App, ui: Ui, item: &'a Item) -> Element<'a, Message> {
    let p = ui.palette;
    match app.preview.panes() {
        Panes::Source => pane(app, ui, item, Side::Source),
        Panes::Output => pane(app, ui, item, Side::Output),
        Panes::Both => row![
            pane(app, ui, item, Side::Source),
            vertical_hairline(p),
            pane(app, ui, item, Side::Output),
        ]
        .into(),
    }
}

fn pane<'a>(app: &'a App, ui: Ui, item: &'a Item, side: Side) -> Element<'a, Message> {
    let p = ui.palette;
    let state = app.preview.side(side);
    let name = match side {
        Side::Source => ui.tr("Kaynak", "Source"),
        Side::Output => "UDF",
    };
    let engine = match state {
        SideState::Ready(document) => Some(document.engine().label(ui.locale)),
        _ => None,
    };
    let heading = container(
        column![
            row![
                text(name).size(BODY),
                Space::new().width(Length::Fill),
                text(page_note(app, ui, side))
                    .size(SMALL)
                    .color(p.text_muted),
            ]
            .spacing(12),
        ]
        .push(engine.map(|engine| text(engine).size(SMALL).color(p.text_muted)))
        .spacing(2),
    )
    .padding([0, 24])
    .width(Length::Fill)
    .height(PANE_HEADING_HEIGHT)
    .align_y(Alignment::Center)
    .style(p.area(p.surface));

    let body = match state {
        SideState::Ready(_) => sheet(app, ui, side),
        SideState::Wanted | SideState::Loading => centred(
            text(match side {
                Side::Source => ui.tr("Kaynak belge açılıyor", "Opening the source document"),
                Side::Output => ui.tr("UDF dosyası okunuyor", "Reading the UDF file"),
            })
            .size(BODY)
            .color(p.text_muted),
        ),
        SideState::Failed(failure) => centred(
            column![
                text(ui.tr("Önizleme açılamadı", "The preview did not open"))
                    .size(BODY)
                    .color(p.error),
                text(failure.title(ui.locale)).size(BODY),
                text(failure.advice(ui.locale))
                    .size(SMALL)
                    .color(p.text_muted),
            ]
            .spacing(6)
            .max_width(360),
        ),
        SideState::NoRenderer(format) => structure(app, ui, item, *format),
        SideState::Absent => centred(
            text(output_absence(ui, item))
                .size(BODY)
                .color(p.text_muted)
                .align_x(Alignment::Center),
        ),
    };
    column![
        heading,
        hairline(p),
        container(body)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(p.area(p.well)),
    ]
    .width(Length::Fill)
    .into()
}

fn centred<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content).center(Length::Fill).padding(24).into()
}

/// Tells why there is no UDF to look at.
fn output_absence(ui: Ui, item: &Item) -> &'static str {
    let (turkish, english) = match &item.status {
        Status::Queued(_) | Status::Converting { .. } => (
            "Dönüştürme bitince UDF dosyası burada görünür.",
            "The UDF file appears here when the conversion is done.",
        ),
        Status::Refused(_) | Status::Failed(_) => {
            ("UDF dosyası yazılmadı.", "No UDF file was written.")
        }
        Status::Cancelled => (
            "Dönüştürme durduruldu, dosya yazılmadı.",
            "The conversion was stopped, no file was written.",
        ),
        _ => (
            "Belge henüz dönüştürülmedi.",
            "The document has not been converted yet.",
        ),
    };
    match ui.locale {
        Locale::Tr => turkish,
        Locale::En => english,
    }
}

/// The page number of one side, or that this side has no such page.
fn page_note(app: &App, ui: Ui, side: Side) -> String {
    let SideState::Ready(document) = app.preview.side(side) else {
        return String::new();
    };
    let (page, count) = (app.preview.page() + 1, document.page_count());
    let more = if document.is_truncated() { "+" } else { "" };
    if page > count {
        return format!("{count} {}", ui.tr("sayfa", "pages"));
    }
    match ui.locale {
        Locale::Tr => format!("Sayfa {page} / {count}{more}"),
        Locale::En => format!("Page {page} of {count}{more}"),
    }
}

fn sheet<'a>(app: &'a App, ui: Ui, side: Side) -> Element<'a, Message> {
    let p = ui.palette;
    let preview = &app.preview;
    let missing_page = || {
        centred(
            text(match side {
                Side::Source => ui.tr("Kaynakta bu sayfa yok.", "The source has no such page."),
                Side::Output => ui.tr("UDF'de bu sayfa yok.", "The UDF has no such page."),
            })
            .size(BODY)
            .color(p.text_muted),
        )
    };
    if let Some(failure) = preview.page_failure(side) {
        return centred(
            column![
                text(ui.tr("Bu sayfa çizilemedi", "This page could not be drawn"))
                    .size(BODY)
                    .color(p.error),
                text(failure.title(ui.locale)).size(BODY),
            ]
            .spacing(6),
        );
    }
    let exists = preview
        .side(side)
        .document()
        .is_some_and(|d| preview.page() < d.page_count());
    if !exists {
        return missing_page();
    }
    // The first frame does not know the size of its pane yet; the empty view reports it.
    let size = preview.page_size(side).unwrap_or(iced::Size::ZERO);
    let colors = PaneColors {
        backdrop: p.well,
        page_edge: p.hairline,
        thumb: p.outline,
        focus: p.accent,
        placeholder: crate::theme::LIGHT.text_muted,
        difference: crate::theme::LIGHT.error,
    };
    let mut view = PageView::new(
        size,
        preview.drawing(side).map(|d| &**d),
        preview.pan(),
        colors,
        Message::Pane,
    )
    .placeholder(ui.tr("Sayfa hazırlanıyor", "Preparing the page"));
    if side == Side::Output
        && let Some(Some(PageComparison::Compared { regions, .. })) = preview.comparison()
    {
        view = view.differences(regions);
    }
    view.into()
}

/// Shown for formats without a page renderer: says so and offers the text Udfora read.
fn structure<'a>(
    app: &'a App,
    ui: Ui,
    item: &'a Item,
    format: SourceFormat,
) -> Element<'a, Message> {
    let p = ui.palette;
    let needs_office = format_capabilities(format).visual == ModeSupport::NeedsLibreOffice;
    let message = if needs_office {
        match ui.locale {
            Locale::Tr => format!(
                "{} sayfalarını önizlemek için LibreOffice gerekir.",
                format.display_name()
            ),
            Locale::En => format!(
                "{} page previews require LibreOffice.",
                format.display_name()
            ),
        }
    } else {
        match format {
            SourceFormat::Txt => ui.tr(
                "Düz metnin sabit bir sayfa düzeni yok.",
                "Plain text has no fixed page layout.",
            ),
            SourceFormat::Pages => ui.tr(
                "Bu Pages dosyasında PDF önizlemesi yok. Belgeyi Pages’te PDF olarak dışa aktarın.",
                "This Pages file has no PDF preview. Export the document as a PDF in Pages.",
            ),
            _ => ui.tr(
                "Bu biçimin sayfa önizlemesi yok.",
                "Page preview is unavailable for this format.",
            ),
        }
        .to_owned()
    };
    let mut content = column![text(message).size(BODY)].spacing(12).max_width(640);
    if needs_office {
        content = content.push(match app.preview.office_render() {
            OfficeRender::Running => column![
                text(ui.tr(
                    "LibreOffice sayfaları hazırlıyor",
                    "LibreOffice is preparing the pages",
                ))
                .size(BODY)
                .color(p.accent),
                label(ui.tr("Durdur", "Stop"), Look::Secondary, p)
                    .on_press(Message::CancelOfficeRender),
            ]
            .spacing(8),
            OfficeRender::Idle => {
                let info = match app.office {
                    Office::Found(status) => status.containment.description(ui.locale),
                    Office::Unavailable => ui.tr(
                        "Ayarlar’dan LibreOffice durumunu yeniden kontrol edin.",
                        "Check LibreOffice again in Settings.",
                    ),
                    Office::Missing => ui.tr(
                        "LibreOffice bu bilgisayarda bulunamadı.",
                        "LibreOffice was not found on this computer.",
                    ),
                    Office::Unknown | Office::Looking => ui.tr(
                        "Bu bilgisayarda LibreOffice aranıyor…",
                        "Looking for LibreOffice on this computer…",
                    ),
                };
                column![
                    label(
                        ui.tr("Önizlemeyi hazırla", "Prepare preview"),
                        Look::Secondary,
                        p,
                    )
                    .on_press_maybe(
                        matches!(app.office, Office::Found(_)).then_some(Message::RenderWithOffice)
                    ),
                    text(info).size(SMALL).color(p.text_muted),
                ]
                .spacing(8)
            }
        });
    }
    if let Some(failure) = app.preview.office_failure() {
        content = content.push(
            column![
                text(failure.title(ui.locale)).size(BODY).color(p.error),
                text(failure.advice(ui.locale))
                    .size(SMALL)
                    .color(p.text_muted),
            ]
            .spacing(4),
        );
    }
    let outline = item
        .report()
        .map(|r| r.outline.as_slice())
        .unwrap_or_default();
    let has_text = outline
        .iter()
        .any(|e| matches!(e, OutlineEntry::Text(_) | OutlineEntry::TableRow(_)));
    if has_text {
        content = content
            .push(Space::new().height(4))
            .push(crate::controls::ledger_heading(
                ui.tr(
                    "Kaynaktan okunan metin yapısı",
                    "Text structure read from the source",
                ),
                "",
                p,
            ))
            .extend(outline.iter().map(|entry| outline_line(ui, entry)));
    } else if item.report().is_none() {
        content = content.push(
            text(ui.tr(
                "Belge dönüştürülünce okunan metin yapısı burada listelenir.",
                "After the conversion, the text structure that was read is listed here.",
            ))
            .size(SMALL)
            .color(p.text_muted),
        );
    }
    scrollable(container(content).padding(24).width(Length::Fill))
        .id("structure")
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn outline_line<'a>(ui: Ui, entry: &'a OutlineEntry) -> Element<'a, Message> {
    let p = ui.palette;
    let note = |content: String, ink: Color| text(content).size(SMALL).color(ink);
    match entry {
        OutlineEntry::Text(content) => text(content).size(BODY).into(),
        OutlineEntry::TableRow(content) => container(text(content).size(BODY))
            .padding([6, 10])
            .width(Length::Fill)
            .style(p.area(mix(p.well, p.surface, 0.6)))
            .into(),
        OutlineEntry::Table { rows, columns } => note(
            match ui.locale {
                Locale::Tr => format!("Tablo: {rows} satır, {columns} sütun"),
                Locale::En => format!("Table: {rows} rows, {columns} columns"),
            },
            p.text_muted,
        )
        .into(),
        OutlineEntry::Image => note(ui.tr("Görsel", "Image").to_owned(), p.text_muted).into(),
        OutlineEntry::PageBreak => {
            note(ui.tr("Sayfa sonu", "Page break").to_owned(), p.text_muted).into()
        }
        OutlineEntry::Unsupported(content) => note(
            format!(
                "{}: {content}",
                ui.tr("Desteklenmeyen öğe", "Unsupported element")
            ),
            p.warning,
        )
        .into(),
        OutlineEntry::More => note(
            ui.tr(
                "Belge devam ediyor; liste burada kesildi.",
                "The document continues; the list stops here.",
            )
            .to_owned(),
            p.text_muted,
        )
        .into(),
    }
}
