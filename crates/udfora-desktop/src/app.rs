//! Application state and everything that can happen to it. Drawing lives in `views`.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use iced::keyboard::{self, key};
use iced::{Event, Size, Subscription, Task, Theme, event, window};
use udfora_convert::external_renderer::{LocalRendererStatus, local_renderer_status};
use udfora_convert::{ConversionRecommendation, ModeSupport, format_capabilities};
use udfora_core::{Locale, SecurityLimits, SourceFormat};

use crate::controls;
use crate::integration::MenuStatus;
use crate::jobs::{self, ConversionOutcome, blocking};
use crate::preferences::{DPI_CHOICES, MAX_ACTIVE, Preferences, Store, allowed_folder};
use crate::preview::page_view::PaneEvent;
use crate::preview::{Finished, Panes, Preview, Side, SideState, Target, Zoom};
use crate::queue::{Insight, Item, Queue, Status};
use crate::text::{Failure, FailureKind, ModeChoice, tr};
use crate::theme::{Palette, ThemePreference};

pub const SIDEBAR_WIDTH: f32 = 304.0;
pub const FINDINGS_WIDTH: f32 = 328.0;
/// From this window width on the findings fit next to the page.
const WIDE_WINDOW: f32 = 1180.0;
const COMPACT_WINDOW: f32 = 900.0;
/// Two pages next to each other stay readable from this width on.
const TWO_PANES: f32 = 900.0;
/// A second request to close ends the program at once, but a double click is not a second request.
const FORCED_CLOSE_AFTER: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Office {
    Unknown,
    Looking,
    Found(LocalRendererStatus),
    Missing,
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsWarning {
    Load,
    Save,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Open {
    Udf,
    Folder,
}

#[derive(Debug, Clone)]
pub enum Message {
    PickFiles,
    FilesPicked(Vec<PathBuf>),
    FileHovered,
    HoverLeft,
    FileDropped(PathBuf),
    ShowDocuments(bool),
    Select(usize),
    SelectNeighbour {
        below: bool,
    },
    Remove(usize),
    SetMode(ModeChoice),
    ConvertAll,
    Convert {
        id: usize,
        mode: ModeChoice,
    },
    RetryWithNewName(usize),
    Converted(usize, ConversionOutcome),
    Cancel(usize),
    CancelAll,
    Inspected(
        usize,
        Result<Option<Box<ConversionRecommendation>>, Failure>,
    ),
    OpenOutput(Open),
    OutputOpened(usize, u32, Result<(), Failure>),
    DismissNotice,
    LookForOffice,
    OfficeLookedUp(Office),
    ShowSettings(bool),
    ShowFindings(bool),
    ScrollFindings {
        forward: bool,
    },
    SetLocale(Locale),
    SetTheme(ThemePreference),
    SystemTheme(iced::theme::Mode),
    SetDpi(u16),
    SetParallelism(usize),
    SetNumberCopies(bool),
    SetDefaultMode(ModeChoice),
    PickFolder,
    FolderPicked(Option<PathBuf>),
    FolderChecked(Option<PathBuf>),
    BesideSource,
    SettingsSaved(bool),
    RetrySave,
    InstallMenu,
    AskRemoveMenu(bool),
    RemoveMenu,
    MenuChanged(MenuStatus),
    SetPanes(Panes),
    GoToPage(usize),
    TurnPage {
        forward: bool,
    },
    PageTyped(String),
    PageEntered,
    SetZoom(Zoom),
    StepZoom {
        larger: bool,
    },
    Pane(PaneEvent),
    Previewed(Finished),
    RenderWithOffice,
    CancelOfficeRender,
    MoveFocus {
        backwards: bool,
    },
    Escape,
    ToggleSettings,
    WindowOpened(window::Id, Size),
    WindowResized(Size),
    WindowRescaled(f32),
    CloseRequested,
}

pub struct App {
    pub preferences: Preferences,
    store: Store,
    saving: bool,
    needs_save: bool,
    pub settings_warning: Option<SettingsWarning>,
    pub menus: MenuStatus,
    pub folder_error: bool,
    pub checking_folder: bool,
    system_is_dark: bool,
    pub queue: Queue,
    pub selected: Option<usize>,
    pub mode: ModeChoice,
    pub show_documents: bool,
    pub can_drop: bool,
    pub preview: Preview,
    pub show_settings: bool,
    /// `None` until the reader decides; then the window width no longer matters.
    show_findings: Option<bool>,
    pub window: Size,
    /// Text in the page field while someone types.
    pub typed_page: Option<String>,
    pub office: Office,
    inspecting: Option<(usize, Arc<AtomicBool>)>,
    pub opening: Option<Open>,
    picking: bool,
    hovering: usize,
    closing: Option<Instant>,
    pub notice: Option<Failure>,
}

impl App {
    pub fn new(files: Vec<PathBuf>, store: Store) -> (Self, Task<Message>) {
        let (preferences, settings_warning) = match store.load() {
            Ok(prefs) => (prefs, None),
            Err(_) => (Preferences::default(), Some(SettingsWarning::Load)),
        };
        let mut app = Self {
            mode: preferences.default_mode,
            preferences,
            store,
            saving: false,
            needs_save: false,
            settings_warning,
            menus: MenuStatus::Idle,
            folder_error: false,
            checking_folder: false,
            system_is_dark: false,
            queue: Queue::default(),
            selected: None,
            show_documents: true,
            // Iced 0.14 cannot receive file-drop events on native Wayland.
            can_drop: !(cfg!(target_os = "linux")
                && (std::env::var_os("WAYLAND_DISPLAY").is_some()
                    || std::env::var_os("WAYLAND_SOCKET").is_some())),
            preview: Preview::default(),
            show_settings: false,
            show_findings: None,
            window: crate::WINDOW_SIZE,
            typed_page: None,
            office: Office::Unknown,
            inspecting: None,
            opening: None,
            picking: false,
            hovering: 0,
            closing: None,
            notice: None,
        };
        app.selected = app.queue.add(files);
        let start = Task::batch([
            iced::system::theme().map(Message::SystemTheme),
            app.update(Message::LookForOffice),
        ]);
        (app, start)
    }

    pub fn title(&self) -> String {
        match self.selected.and_then(|id| self.queue.get(id)) {
            Some(item) => format!("{} · Udfora", crate::text::elide_middle(&item.name, 60)),
            None => "Udfora".to_owned(),
        }
    }

    pub fn palette(&self) -> Palette {
        self.preferences.theme.palette(self.system_is_dark)
    }

    pub fn iced_theme(&self) -> Theme {
        self.palette().iced_theme()
    }

    pub fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            event::listen_with(window_message),
            iced::system::theme_changes().map(Message::SystemTheme),
        ])
    }

    pub fn selected_item(&self) -> Option<&Item> {
        self.queue.get(self.selected?)
    }

    pub fn is_closing(&self) -> bool {
        self.closing.is_some()
    }

    pub fn is_drop_target(&self) -> bool {
        self.hovering > 0
    }

    pub fn is_wide(&self) -> bool {
        self.window.width >= WIDE_WINDOW
    }

    pub fn is_compact(&self) -> bool {
        self.window.width < COMPACT_WINDOW
    }

    pub fn detail_width(&self) -> f32 {
        if self.is_compact() {
            self.window.width
        } else {
            self.window.width - SIDEBAR_WIDTH
        }
    }

    pub fn findings_visible(&self) -> bool {
        self.show_findings.unwrap_or(self.is_wide())
    }

    /// Why the chosen mode cannot be used for this document, if so.
    pub fn mode_obstacle(&self, item: &Item) -> Option<ModeSupport> {
        let mode = self.mode.explicit()?;
        let capabilities = format_capabilities(expected_format(item)?);
        let support = match mode {
            udfora_core::ConversionMode::Editable => capabilities.editable,
            udfora_core::ConversionMode::VisualPreservation => capabilities.visual,
        };
        (!support.is_available(!matches!(
            self.office,
            Office::Missing | Office::Unavailable
        )))
        .then_some(support)
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        if self.is_closing()
            && !matches!(
                message,
                Message::CloseRequested
                    | Message::Converted(..)
                    | Message::Previewed(_)
                    | Message::MenuChanged(_)
                    | Message::SettingsSaved(_)
                    | Message::Inspected(..)
            )
        {
            return Task::none();
        }
        let task = self.handle(message);
        Task::batch([task, self.settle()])
    }

    fn handle(&mut self, message: Message) -> Task<Message> {
        if self.show_settings {
            match message {
                Message::ConvertAll
                | Message::SelectNeighbour { .. }
                | Message::OpenOutput(_)
                | Message::StepZoom { .. }
                | Message::SetZoom(_) => return Task::none(),
                Message::TurnPage { forward } => {
                    let delta = (self.window.height - 96.0).max(64.0);
                    return iced::widget::operation::scroll_by(
                        "settings",
                        iced::widget::scrollable::AbsoluteOffset {
                            x: 0.0,
                            y: if forward { delta } else { -delta },
                        },
                    );
                }
                Message::GoToPage(0) => {
                    return iced::widget::operation::scroll_to(
                        "settings",
                        iced::widget::scrollable::AbsoluteOffset { x: 0.0, y: 0.0 },
                    );
                }
                Message::GoToPage(_) => return iced::widget::operation::snap_to_end("settings"),
                _ => {}
            }
        }
        match message {
            Message::PickFiles => return self.pick_files(),
            Message::FilesPicked(paths) => {
                self.picking = false;
                if !paths.is_empty() {
                    self.add(paths, true);
                }
            }
            Message::FileHovered => self.hovering += 1,
            Message::HoverLeft => self.hovering = 0,
            Message::FileDropped(path) => {
                // Every dropped file arrives on its own; the first one gets selected.
                let is_first = std::mem::take(&mut self.hovering) > 0;
                self.add(vec![path], is_first);
            }
            Message::ShowDocuments(show) => self.show_documents = show,
            Message::Select(id) => {
                self.select(Some(id));
                self.show_documents = false;
            }
            Message::SelectNeighbour { below } => {
                self.select(self.queue.neighbour(self.selected, below));
            }
            Message::Remove(id) => {
                let neighbour = self.queue.remove(id);
                if self.selected == Some(id) {
                    self.select(neighbour);
                }
            }
            Message::SetMode(mode) => self.mode = mode,
            Message::ConvertAll => self.queue.request_all(self.mode, &self.preferences),
            Message::Convert { id, mode } => self.queue.request(id, mode, &self.preferences),
            Message::RetryWithNewName(id) => self.queue.retry_with_new_name(id, &self.preferences),
            Message::Converted(id, outcome) => self.queue.finish(id, outcome),
            Message::Cancel(id) => self.queue.cancel(id),
            Message::CancelAll => self.queue.cancel_all(),
            Message::Inspected(id, result) => {
                let cancelled = self
                    .inspecting
                    .take()
                    .is_some_and(|(_, flag)| flag.load(Ordering::Relaxed));
                let insight = if cancelled {
                    Insight::Unknown
                } else {
                    match result {
                        Ok(Some(rec)) => Insight::Known((*rec).into()),
                        Ok(None) => Insight::Deferred,
                        Err(failure) => Insight::Unclear(failure),
                    }
                };
                self.queue.set_insight(id, insight);
            }
            Message::OpenOutput(kind) => {
                let Some(item) = self.selected_item() else {
                    return Task::none();
                };
                let Some(output) = item.written_output().cloned() else {
                    return Task::none();
                };
                if self.opening.is_some() {
                    return Task::none();
                }
                let (id, revision) = (item.id, item.revision);
                self.opening = Some(kind);
                self.notice = None;
                return blocking(
                    move || match kind {
                        Open::Udf => output.open(),
                        Open::Folder => output.open_folder(),
                    },
                    Err,
                    move |result| Message::OutputOpened(id, revision, result),
                );
            }
            Message::OutputOpened(id, revision, result) => {
                self.opening = None;
                if self.queue.get(id).is_some_and(|item| {
                    item.revision == revision && item.written_output().is_some()
                }) && let Err(failure) = result
                {
                    if failure.kind == FailureKind::OutputChanged {
                        self.queue.finish(id, ConversionOutcome::Failed(failure));
                    } else if self.selected == Some(id) {
                        self.notice = Some(failure);
                    }
                }
            }
            Message::DismissNotice => self.notice = None,
            Message::LookForOffice => {
                if self.office != Office::Looking {
                    self.office = Office::Looking;
                    return blocking(
                        || local_renderer_status().map_or(Office::Missing, Office::Found),
                        |_| Office::Unavailable,
                        Message::OfficeLookedUp,
                    );
                }
            }
            Message::OfficeLookedUp(office) => {
                self.office = office;
                if self.show_settings {
                    self.forget_recommendations();
                }
            }
            Message::ToggleSettings => {
                return self.handle(Message::ShowSettings(!self.show_settings));
            }
            Message::ShowSettings(show) => {
                self.show_settings = show;
                if self.menus == MenuStatus::ConfirmRemoval {
                    self.menus = MenuStatus::Idle;
                }
            }
            Message::ShowFindings(show) => {
                self.show_findings = Some(show);
                self.update_default_panes();
            }
            Message::ScrollFindings { forward } => {
                if self.findings_visible() && !self.show_settings {
                    return iced::widget::operation::scroll_by(
                        "findings",
                        iced::widget::scrollable::AbsoluteOffset {
                            x: 0.0,
                            y: if forward { 96.0 } else { -96.0 },
                        },
                    );
                }
            }
            Message::SetLocale(locale) => self.edit_preferences(|p| p.locale = locale),
            Message::SetTheme(theme) => self.edit_preferences(|p| p.theme = theme),
            Message::SystemTheme(mode) => self.system_is_dark = mode == iced::theme::Mode::Dark,
            Message::SetDpi(dpi) => {
                if DPI_CHOICES.contains(&dpi) && self.preferences.dpi != dpi {
                    self.edit_preferences(|p| p.dpi = dpi);
                    self.forget_recommendations();
                }
            }
            Message::SetParallelism(n) => {
                self.edit_preferences(|p| p.parallelism = n.clamp(1, MAX_ACTIVE))
            }
            Message::SetNumberCopies(enabled) => {
                self.edit_preferences(|p| p.number_copies = enabled)
            }
            Message::SetDefaultMode(mode) => {
                self.edit_preferences(|p| p.default_mode = mode);
                if self.queue.items().is_empty() {
                    self.mode = mode;
                }
            }
            Message::PickFolder => return self.pick_folder(),
            Message::FolderPicked(path) => {
                self.picking = false;
                if let Some(path) = path {
                    self.checking_folder = true;
                    return blocking(
                        move || {
                            if !allowed_folder(&path) {
                                return None;
                            }
                            path.canonicalize()
                                .ok()
                                .filter(|p| allowed_folder(p) && p.is_dir())
                        },
                        |_| None,
                        Message::FolderChecked,
                    );
                }
            }
            Message::FolderChecked(path) => {
                self.checking_folder = false;
                self.folder_error = path.is_none();
                if path.is_some() {
                    self.edit_preferences(|p| p.output_folder = path);
                }
            }
            Message::BesideSource => {
                self.folder_error = false;
                self.edit_preferences(|p| p.output_folder = None);
            }
            Message::SettingsSaved(ok) => {
                self.saving = false;
                self.settings_warning = (!ok).then_some(SettingsWarning::Save);
            }
            Message::RetrySave => self.needs_save = true,
            Message::InstallMenu => {
                if self.menus != MenuStatus::Working {
                    let locale = self.preferences.locale;
                    self.menus = MenuStatus::Working;
                    return blocking(
                        move || MenuStatus::install(locale),
                        |_| MenuStatus::Failed,
                        Message::MenuChanged,
                    );
                }
            }
            Message::AskRemoveMenu(ask) => {
                if self.menus != MenuStatus::Working {
                    self.menus = if ask {
                        MenuStatus::ConfirmRemoval
                    } else {
                        MenuStatus::Idle
                    };
                }
            }
            Message::RemoveMenu => {
                if self.menus == MenuStatus::ConfirmRemoval {
                    self.menus = MenuStatus::Working;
                    return blocking(
                        MenuStatus::remove,
                        |_| MenuStatus::Failed,
                        Message::MenuChanged,
                    );
                }
            }
            Message::MenuChanged(result) => self.menus = result,
            Message::SetPanes(panes) => self.preview.choose_panes(panes),
            // In a narrow window findings replace the pages. The ordinary page
            // keys should scroll the visible panel, never turn a hidden page.
            Message::GoToPage(page) if self.findings_replace_preview() => {
                return if page == 0 {
                    iced::widget::operation::scroll_to(
                        "findings",
                        iced::widget::scrollable::AbsoluteOffset { x: 0.0, y: 0.0 },
                    )
                } else {
                    iced::widget::operation::snap_to_end("findings")
                };
            }
            Message::TurnPage { forward } if self.findings_replace_preview() => {
                return self.handle(Message::ScrollFindings { forward });
            }
            Message::GoToPage(page) => {
                self.typed_page = None;
                self.preview.go_to(page);
            }
            Message::TurnPage { forward } => {
                self.typed_page = None;
                let page = self.preview.page();
                self.preview.go_to(if forward {
                    page.saturating_add(1)
                } else {
                    page.saturating_sub(1)
                });
            }
            Message::PageTyped(text) => {
                if text.len() <= 5 && text.chars().all(|c| c.is_ascii_digit()) {
                    self.typed_page = Some(text);
                }
            }
            Message::PageEntered => {
                let page = self.typed_page.take().and_then(|t| t.parse::<usize>().ok());
                if let Some(page) = page {
                    self.preview.go_to(page.saturating_sub(1));
                }
            }
            Message::SetZoom(zoom) => self.preview.set_zoom(zoom),
            Message::StepZoom { larger } => self.preview.step_zoom(larger),
            Message::Pane(event) => match event {
                PaneEvent::Resized(size) => self.preview.set_pane_size(size),
                PaneEvent::Panned(pan) => self.preview.set_pan(pan),
                PaneEvent::Turned { forward } => {
                    self.typed_page = None;
                    self.preview.turn(forward);
                }
                PaneEvent::Zoomed { larger } => self.preview.step_zoom(larger),
            },
            Message::Previewed(finished) => {
                self.preview.finish(finished);
                if let SideState::Failed(failure) = self.preview.side(Side::Output)
                    && failure.kind == FailureKind::OutputChanged
                    && let Some(id) = self.selected
                {
                    self.queue
                        .finish(id, ConversionOutcome::Failed(failure.clone()));
                }
            }
            Message::RenderWithOffice => {
                if let Some(job) = self.preview.render_with_office() {
                    return preview_task(job);
                }
            }
            Message::CancelOfficeRender => self.preview.cancel_office_render(),
            Message::MoveFocus { backwards } => return controls::move_focus(backwards),
            Message::Escape => {
                if self.menus == MenuStatus::ConfirmRemoval {
                    self.menus = MenuStatus::Idle;
                } else if self.show_settings {
                    self.show_settings = false;
                } else if self.notice.is_some() || self.typed_page.is_some() {
                    self.notice = None;
                    self.typed_page = None;
                } else if self.findings_visible() && !self.is_wide() {
                    self.show_findings = Some(false);
                } else if self.is_compact() {
                    self.show_documents = true;
                }
            }
            Message::WindowOpened(id, size) => {
                self.window = size;
                self.update_default_panes();
                return Task::batch([
                    window::scale_factor(id).map(Message::WindowRescaled),
                    window::monitor_size(id).and_then(move |monitor| {
                        let fitted = opening_size(size, monitor);
                        if fitted == size {
                            Task::none()
                        } else {
                            window::resize(id, fitted)
                        }
                    }),
                ]);
            }
            Message::WindowResized(size) => {
                self.window = size;
                self.update_default_panes();
            }
            Message::WindowRescaled(scale) => self.preview.set_window_scale(scale),
            Message::CloseRequested => return self.close(),
        }
        Task::none()
    }

    pub fn findings_replace_preview(&self) -> bool {
        self.findings_visible() && !self.is_wide()
    }

    fn edit_preferences(&mut self, edit: impl FnOnce(&mut Preferences)) {
        let previous = self.preferences.clone();
        edit(&mut self.preferences);
        self.needs_save |= self.preferences != previous;
    }

    fn forget_recommendations(&mut self) {
        if let Some((_, cancel)) = &self.inspecting {
            cancel.store(true, Ordering::Relaxed);
        }
        self.queue.forget_recommendations();
    }

    fn pick_folder(&mut self) -> Task<Message> {
        if self.checking_folder || std::mem::replace(&mut self.picking, true) {
            return Task::none();
        }
        let dialog = rfd::AsyncFileDialog::new().set_title(tr(
            self.preferences.locale,
            "Çıktı klasörünü seçin",
            "Choose the output folder",
        ));
        Task::perform(dialog.pick_folder(), |folder| {
            Message::FolderPicked(folder.map(|f| f.path().to_path_buf()))
        })
    }

    fn pick_files(&mut self) -> Task<Message> {
        if std::mem::replace(&mut self.picking, true) {
            return Task::none();
        }
        let dialog = rfd::AsyncFileDialog::new()
            .set_title(tr(
                self.preferences.locale,
                "Dönüştürülecek belgeleri seçin",
                "Choose documents to convert",
            ))
            .add_filter(
                tr(
                    self.preferences.locale,
                    "Desteklenen belgeler",
                    "Supported documents",
                ),
                &udfora_platform::all_extensions(),
            )
            .add_filter(
                tr(self.preferences.locale, "Tüm dosyalar", "All files"),
                &["*"],
            );
        Task::perform(dialog.pick_files(), |files| {
            let paths = files.unwrap_or_default();
            Message::FilesPicked(paths.iter().map(|f| f.path().to_path_buf()).collect())
        })
    }

    fn add(&mut self, paths: Vec<PathBuf>, select: bool) {
        let first = self.queue.add(paths);
        if select || self.selected.is_none() {
            self.select(first.or(self.selected));
        }
        self.show_settings = false;
        self.show_documents = true;
        if self.menus == MenuStatus::ConfirmRemoval {
            self.menus = MenuStatus::Idle;
        }
    }

    fn select(&mut self, id: Option<usize>) {
        if self.selected != id {
            self.selected = id;
            self.typed_page = None;
            self.notice = None;
        }
    }

    fn update_default_panes(&mut self) {
        let findings = if self.findings_visible() {
            FINDINGS_WIDTH
        } else {
            0.0
        };
        let room = self.detail_width() - findings;
        self.preview.set_default_panes(if room >= TWO_PANES {
            Panes::Both
        } else {
            Panes::Output
        });
    }

    fn close(&mut self) -> Task<Message> {
        match self.closing {
            None => {
                self.closing = Some(Instant::now());
                self.queue.cancel_all();
                self.preview.shut_down();
                Task::none()
            }
            Some(since) if since.elapsed() >= FORCED_CLOSE_AFTER => iced::exit(),
            Some(_) => Task::none(),
        }
    }

    /// Starts whatever became possible after a change: conversions, a look into the selected
    /// document, preview work, or the end of the program.
    fn settle(&mut self) -> Task<Message> {
        if let Some((id, cancel)) = &self.inspecting
            && (self.is_closing()
                || self.selected != Some(*id)
                || !self
                    .queue
                    .get(*id)
                    .is_some_and(|item| matches!(item.status, Status::Ready)))
        {
            cancel.store(true, Ordering::Relaxed);
        }
        let mut tasks = Vec::new();
        // A single writer coalesces rapid changes. An old save must not land after a newer one.
        if self.needs_save && !self.saving {
            self.needs_save = false;
            self.saving = true;
            let prefs = self.preferences.clone();
            let store = self.store.clone();
            tasks.push(blocking(
                move || store.save(&prefs).is_ok(),
                |_| false,
                Message::SettingsSaved,
            ));
        }
        if self.closing.is_some() {
            if self.queue.active_count() == 0
                && !self.preview.owns_temporary_files()
                && !self.saving
                && self.menus != MenuStatus::Working
                && self.inspecting.is_none()
            {
                tasks.push(iced::exit());
            }
            return Task::batch(tasks);
        }
        for (id, request) in self.queue.start_next(self.preferences.parallelism) {
            tasks.push(blocking(
                move || request.run(),
                ConversionOutcome::Failed,
                move |outcome| Message::Converted(id, outcome),
            ));
        }
        self.preview.show(self.preview_target());
        tasks.extend(self.preview.next_jobs().into_iter().map(preview_task));
        tasks.extend(self.look_into_selected());
        Task::batch(tasks)
    }

    fn preview_target(&self) -> Option<Target> {
        let item = self.selected_item()?;
        if matches!(item.status, Status::Rejected(_)) {
            return None;
        }
        Some(Target {
            item: item.id,
            source: item.path.clone(),
            output: item.written_output().cloned(),
            revision: item.revision,
        })
    }

    fn look_into_selected(&mut self) -> Option<Task<Message>> {
        let item = self.selected_item()?;
        let wanted = matches!(item.status, Status::Ready)
            && matches!(item.insight, Insight::Unknown)
            && self.inspecting.is_none()
            // LibreOffice has to read these two. That takes seconds and leaves temporary files if
            // the window closes meanwhile, so the conversion itself is the first look.
            && !matches!(
                expected_format(item),
                Some(SourceFormat::Doc | SourceFormat::Xls)
            );
        if !wanted {
            return None;
        }
        let (id, path) = (item.id, item.path.clone());
        let cancel = Arc::default();
        self.inspecting = Some((id, Arc::clone(&cancel)));
        let dpi = self.preferences.dpi;
        self.queue.set_insight(id, Insight::Looking);
        Some(blocking(
            move || jobs::inspect(&path, dpi, cancel).map(|result| result.map(Box::new)),
            Err,
            move |result| Message::Inspected(id, result),
        ))
    }
}

/// The format of a document: what its bytes say if they were read already, else its extension.
pub fn expected_format(item: &Item) -> Option<SourceFormat> {
    if let Some(report) = item.report() {
        return Some(report.format);
    }
    if let Insight::Known(recommendation) = &item.insight {
        return Some(recommendation.format);
    }
    udfora_platform::format_for_extension(item.path.extension()?.to_str()?)
}

fn preview_task(job: crate::preview::Job) -> Task<Message> {
    let receipt = job.receipt();
    blocking(
        move || job.run(&SecurityLimits::default()),
        move |failure| receipt.failed(failure),
        Message::Previewed,
    )
}

/// Iced reports both sizes in logical pixels. Leave room for window decorations on
/// scaled screens, while respecting the size the window manager actually granted.
fn opening_size(requested: Size, monitor: Size) -> Size {
    Size::new(
        requested
            .width
            .min((monitor.width - 32.0).max(crate::MIN_WINDOW_SIZE.width)),
        requested
            .height
            .min((monitor.height - 64.0).max(crate::MIN_WINDOW_SIZE.height)),
    )
}

fn window_message(event: Event, status: event::Status, id: window::Id) -> Option<Message> {
    match event {
        Event::Window(event) => match event {
            window::Event::Opened { size, .. } => Some(Message::WindowOpened(id, size)),
            window::Event::Resized(size) => Some(Message::WindowResized(size)),
            window::Event::Rescaled(scale) => Some(Message::WindowRescaled(scale)),
            window::Event::CloseRequested => Some(Message::CloseRequested),
            window::Event::FileHovered(_) => Some(Message::FileHovered),
            window::Event::FilesHoveredLeft => Some(Message::HoverLeft),
            window::Event::FileDropped(path) => Some(Message::FileDropped(path)),
            _ => None,
        },
        Event::Keyboard(keyboard::Event::KeyPressed {
            key,
            modifiers,
            repeat,
            ..
        }) if status == event::Status::Ignored => shortcut(&key, modifiers).filter(|message| {
            !repeat || !modifiers.command() || matches!(message, Message::StepZoom { .. })
        }),
        _ => None,
    }
}

/// Keyboard shortcuts. `command` is Cmd on macOS and Ctrl elsewhere.
fn shortcut(key: &keyboard::Key, modifiers: keyboard::Modifiers) -> Option<Message> {
    use key::Named;
    if modifiers.command() {
        return match key.as_ref() {
            keyboard::Key::Character("o" | "O") if modifiers.shift() => {
                Some(Message::OpenOutput(Open::Udf))
            }
            keyboard::Key::Character("f" | "F") if modifiers.shift() => {
                Some(Message::OpenOutput(Open::Folder))
            }
            keyboard::Key::Character("o" | "O") => Some(Message::PickFiles),
            keyboard::Key::Character(",") => Some(Message::ToggleSettings),
            keyboard::Key::Character(".") => Some(Message::CancelAll),
            keyboard::Key::Character("+" | "=") => Some(Message::StepZoom { larger: true }),
            keyboard::Key::Character("-") => Some(Message::StepZoom { larger: false }),
            keyboard::Key::Character("0") => Some(Message::SetZoom(Zoom::FitWidth)),
            keyboard::Key::Named(Named::Enter) => Some(Message::ConvertAll),
            keyboard::Key::Named(Named::PageDown) => {
                Some(Message::ScrollFindings { forward: true })
            }
            keyboard::Key::Named(Named::PageUp) => Some(Message::ScrollFindings { forward: false }),
            _ => None,
        };
    }
    let keyboard::Key::Named(named) = key else {
        return None;
    };
    if *named == Named::Tab {
        return Some(Message::MoveFocus {
            backwards: modifiers.shift(),
        });
    }
    if !modifiers.is_empty() {
        return None;
    }
    match named {
        Named::PageDown => Some(Message::TurnPage { forward: true }),
        Named::PageUp => Some(Message::TurnPage { forward: false }),
        Named::Home => Some(Message::GoToPage(0)),
        Named::End => Some(Message::GoToPage(usize::MAX)),
        Named::ArrowDown => Some(Message::SelectNeighbour { below: true }),
        Named::ArrowUp => Some(Message::SelectNeighbour { below: false }),
        Named::Escape => Some(Message::Escape),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::tests::docx;

    fn app_with(names: &[&str]) -> (tempfile::TempDir, App) {
        let dir = tempfile::tempdir().unwrap();
        let paths = names
            .iter()
            .map(|name| {
                let path = dir.path().join(name);
                std::fs::write(&path, docx(&["Davacı vekili"])).unwrap();
                path
            })
            .collect();
        let (app, _start) = App::new(paths, Store::under(dir.path()));
        (dir, app)
    }

    /// Runs the conversion the application asked for, without a window.
    fn convert_now(app: &mut App, id: usize) {
        let item = app.queue.get(id).unwrap();
        assert!(matches!(item.status, Status::Converting { .. }), "{item:?}");
        let outcome = jobs::tests::request(item.path.clone(), app.mode).run();
        let _ = app.update(Message::Converted(id, outcome));
    }

    #[test]
    fn files_from_the_command_line_are_listed_and_the_first_is_selected() {
        let (_dir, app) = app_with(&["a.docx", "b.docx"]);
        assert_eq!(app.queue.items().len(), 2);
        assert_eq!(app.selected, Some(app.queue.items()[0].id));
        assert!(matches!(app.queue.items()[0].insight, Insight::Looking));
        assert!(matches!(app.queue.items()[1].insight, Insight::Unknown));
        assert!(app.title().starts_with("a.docx"));
    }

    #[test]
    fn a_conversion_goes_from_ready_to_a_preview_of_the_written_file() {
        let (_dir, mut app) = app_with(&["a.docx"]);
        let id = app.selected.unwrap();
        assert!(matches!(app.preview.side(Side::Output), SideState::Absent));
        let _ = app.update(Message::ConvertAll);
        let _ = app.update(Message::ConvertAll);
        assert_eq!(app.queue.active_count(), 1, "a double click converts once");
        convert_now(&mut app, id);
        assert!(matches!(app.queue.items()[0].status, Status::Completed(_)));
        assert!(!matches!(app.preview.side(Side::Output), SideState::Absent));

        // A missing association leaves the saved UDF usable. A replaced UDF must
        // disappear from both the queue's success count and the preview cache.
        let revision = app.selected_item().unwrap().revision;
        let failed_open =
            |revision, kind| Message::OutputOpened(id, revision, Err(Failure::new(kind)));
        let _ = app.update(failed_open(revision, FailureKind::NoViewer));
        assert!(app.selected_item().unwrap().written_output().is_some());
        assert_eq!(app.notice.as_ref().unwrap().kind, FailureKind::NoViewer);
        let _ = app.update(Message::DismissNotice);
        let _ = app.update(failed_open(revision - 1, FailureKind::OutputChanged));
        assert!(app.selected_item().unwrap().written_output().is_some());
        let _ = app.update(failed_open(revision, FailureKind::OutputChanged));
        assert!(matches!(&app.selected_item().unwrap().status,
            Status::Failed(e) if e.kind == FailureKind::OutputChanged));
        assert!(matches!(app.preview.side(Side::Output), SideState::Absent));
        assert_eq!(app.preview.panes(), Panes::Source);
    }

    #[test]
    fn an_explicit_mode_is_never_replaced() {
        let (_dir, mut app) = app_with(&["a.docx"]);
        for mode in [ModeChoice::Visual, ModeChoice::Editable] {
            let _ = app.update(Message::SetMode(mode));
            let recommendation = jobs::inspect(
                &app.queue.items()[0].path,
                app.preferences.dpi,
                Arc::default(),
            )
            .unwrap()
            .unwrap();
            let id = app.selected.unwrap();
            let _ = app.update(Message::Inspected(id, Ok(Some(Box::new(recommendation)))));
            assert_eq!(app.mode, mode);
        }
    }

    #[test]
    fn a_mode_that_needs_libreoffice_is_flagged_only_when_it_is_missing() {
        let (_dir, mut app) = app_with(&["a.docx", "b.txt"]);
        let _ = app.update(Message::SetMode(ModeChoice::Visual));
        let obstacle = |app: &App, index: usize| app.mode_obstacle(&app.queue.items()[index]);
        let _ = app.update(Message::OfficeLookedUp(Office::Found(
            LocalRendererStatus {
                kind: udfora_convert::ExternalRendererKind::NativeBinary,
                containment: udfora_convert::external_renderer::RendererContainment::KernelSandbox,
            },
        )));
        assert_eq!(obstacle(&app, 0), None);
        assert_eq!(obstacle(&app, 1), Some(ModeSupport::Unsupported));
        let _ = app.update(Message::OfficeLookedUp(Office::Missing));
        assert_eq!(obstacle(&app, 0), Some(ModeSupport::NeedsLibreOffice));
        let _ = app.update(Message::SetMode(ModeChoice::Editable));
        assert_eq!(obstacle(&app, 0), None);
    }

    #[test]
    fn closing_cancels_everything_and_waits_for_running_conversions() {
        let (_dir, mut app) = app_with(&["a.docx", "b.docx", "c.docx"]);
        let _ = app.update(Message::ConvertAll);
        assert_eq!(app.queue.active_count(), 2);
        let _ = app.update(Message::CloseRequested);
        assert!(app.is_closing());
        assert_eq!(app.queue.active_count(), 2, "still stopping");
        let _ = app.update(Message::CloseRequested);
        assert!(app.is_closing());

        let ids: Vec<usize> = app.queue.items().iter().map(|i| i.id).collect();
        let _ = app.update(Message::Converted(ids[0], ConversionOutcome::Cancelled));
        assert_eq!(
            app.queue.active_count(),
            1,
            "nothing new starts while closing"
        );
        let _ = app.update(Message::Converted(ids[1], ConversionOutcome::Cancelled));
        assert_eq!(app.queue.active_count(), 0);
    }

    #[test]
    fn removing_the_last_document_returns_to_the_empty_state() {
        let (_dir, mut app) = app_with(&["a.docx", "b.docx"]);
        let ids: Vec<usize> = app.queue.items().iter().map(|i| i.id).collect();
        let _ = app.update(Message::Remove(ids[0]));
        assert_eq!(app.selected, Some(ids[1]));
        let _ = app.update(Message::Remove(ids[1]));
        assert_eq!(app.selected, None);
        assert_eq!(app.preview.target_item(), None);
        assert_eq!(app.title(), "Udfora");
        let _ = app.update(Message::SelectNeighbour { below: true });
        assert_eq!(app.selected, None);
    }

    #[test]
    fn several_dropped_files_select_the_first_one_only() {
        let (dir, mut app) = app_with(&["a.docx"]);
        let before = app.selected;
        for _ in 0..3 {
            let _ = app.update(Message::FileHovered);
        }
        assert!(app.is_drop_target());
        for name in ["x.heic", "y.docx", "z.docx"] {
            let path = dir.path().join(name);
            std::fs::write(&path, "x").unwrap();
            let _ = app.update(Message::FileDropped(path));
        }
        assert!(!app.is_drop_target());
        assert_ne!(app.selected, before);
        assert_eq!(app.selected_item().unwrap().name, "x.heic");
        assert_eq!(
            matches!(&app.selected_item().unwrap().status, Status::Ready),
            cfg!(feature = "heic")
        );
    }

    #[test]
    fn the_page_field_takes_digits_only_and_nonsense_goes_nowhere() {
        let (_dir, mut app) = app_with(&["a.docx"]);
        for text in ["12a", "-1", "123456"] {
            let _ = app.update(Message::PageTyped(text.to_owned()));
            assert_eq!(app.typed_page, None, "{text}");
        }
        let _ = app.update(Message::PageTyped("99999".to_owned()));
        let _ = app.update(Message::PageEntered);
        assert_eq!((app.typed_page.clone(), app.preview.page()), (None, 0));
        let _ = app.update(Message::PageTyped(String::new()));
        let _ = app.update(Message::PageEntered);
        assert_eq!(app.preview.page(), 0);
    }

    #[test]
    fn shortcuts_use_the_platform_command_key() {
        let character = |c: &str| keyboard::Key::Character(c.into());
        let none = keyboard::Modifiers::empty();
        let command = keyboard::Modifiers::COMMAND;
        assert!(matches!(
            shortcut(&character("o"), command),
            Some(Message::PickFiles)
        ));
        assert!(shortcut(&character("o"), none).is_none());
        let enter = keyboard::Key::Named(key::Named::Enter);
        assert!(matches!(
            shortcut(&enter, command),
            Some(Message::ConvertAll)
        ));
        assert!(shortcut(&enter, none).is_none());
        let tab = keyboard::Key::Named(key::Named::Tab);
        assert!(matches!(
            shortcut(&tab, keyboard::Modifiers::SHIFT),
            Some(Message::MoveFocus { backwards: true })
        ));
    }

    #[test]
    fn language_theme_and_settings_switch_back_and_forth() {
        let (_dir, mut app) = app_with(&[]);
        assert_eq!(app.preferences.locale, Locale::Tr);
        let _ = app.update(Message::SetLocale(Locale::En));
        let _ = app.update(Message::SetTheme(ThemePreference::System));
        let _ = app.update(Message::SystemTheme(iced::theme::Mode::Dark));
        assert_eq!(app.palette(), crate::theme::DARK);
        let _ = app.update(Message::SetTheme(ThemePreference::Light));
        assert_eq!(app.palette(), crate::theme::LIGHT);
        let _ = app.update(Message::ShowSettings(true));
        let _ = app.update(Message::Escape);
        assert!(!app.show_settings);
        assert_eq!(app.preferences.locale, Locale::En);
    }

    #[test]
    fn findings_follow_the_window_until_the_reader_decides() {
        let (_dir, mut app) = app_with(&[]);
        let _ = app.update(Message::WindowResized(Size::new(1300.0, 800.0)));
        assert!(app.findings_visible());
        let _ = app.update(Message::WindowResized(Size::new(1000.0, 800.0)));
        assert!(!app.findings_visible());
        let _ = app.update(Message::ShowFindings(true));
        assert!(app.findings_visible());
        let _ = app.update(Message::WindowResized(Size::new(1300.0, 800.0)));
        let _ = app.update(Message::ShowFindings(false));
        assert!(!app.findings_visible());
    }

    #[test]
    fn scaled_windows_leave_room_for_the_title_bar_and_preserve_user_sizes() {
        let small = Size::new(768.0, 540.0);
        assert_eq!(
            opening_size(crate::WINDOW_SIZE, small),
            Size::new(736.0, 476.0)
        );
        assert_eq!(
            opening_size(crate::MIN_WINDOW_SIZE, small),
            crate::MIN_WINDOW_SIZE
        );
        assert_eq!(
            opening_size(crate::WINDOW_SIZE, Size::new(1920.0, 1080.0)),
            crate::WINDOW_SIZE
        );
    }

    #[test]
    fn shortcuts_in_settings_cannot_start_hidden_conversions_and_escape_cancels_removal() {
        let (_dir, mut app) = app_with(&["a.docx"]);
        let _ = app.update(Message::ToggleSettings);
        let _ = app.update(Message::ConvertAll);
        assert_eq!(app.queue.busy_count(), 0);
        let _ = app.update(Message::AskRemoveMenu(true));
        let _ = app.update(Message::Escape);
        assert_eq!(app.menus, MenuStatus::Idle);
        assert!(app.show_settings);
        let _ = app.update(Message::Escape);
        assert!(!app.show_settings);
    }

    #[test]
    fn stored_defaults_and_mode_for_this_list_are_independent() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::under(dir.path());
        let prefs = Preferences {
            default_mode: ModeChoice::Visual,
            ..Preferences::default()
        };
        store.save(&prefs).unwrap();
        let path = dir.path().join("Pencere.docx");
        std::fs::write(&path, docx(&["Sentetik"])).unwrap();
        let (mut app, _) = App::new(vec![path], store.clone());
        assert_eq!(app.mode, ModeChoice::Visual);
        let _ = app.update(Message::SetMode(ModeChoice::Editable));
        assert_eq!(app.preferences.default_mode, ModeChoice::Visual);
        assert!(!app.saving);
        let _ = app.update(Message::SetDefaultMode(ModeChoice::Automatic));
        assert_eq!(app.mode, ModeChoice::Editable);
        assert_eq!(app.preferences.default_mode, ModeChoice::Automatic);
        assert!(app.saving);
        let _ = app.update(Message::SetDpi(300));
        assert!(
            app.needs_save,
            "queue the latest value while a save is in flight"
        );
        let _ = app.update(Message::SettingsSaved(true));
        assert!(!app.needs_save && app.saving);
        let _ = app.update(Message::SettingsSaved(false));
        assert_eq!(app.settings_warning, Some(SettingsWarning::Save));
        assert!(!app.saving);
    }
}
