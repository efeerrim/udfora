//! State of the page preview: what is open, which page is shown and which work comes next.
//!
//! This module decides, it does not draw and it does not start threads. [`Preview::next_jobs`]
//! hands out at most [`MAX_PREVIEW_JOBS`] pieces of blocking work at a time; the application runs
//! them on background threads and returns the outcome to [`Preview::finish`].

pub mod document;
pub mod fonts;
pub mod layout;
pub mod page_view;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use iced::Size;
use udfora_convert::{ModeSupport, format_capabilities};
use udfora_core::{SecurityLimits, SourceFormat};
use udfora_render::{PREVIEW_DETAIL_MAX_PX, PREVIEW_MAX_PX, PageComparison};

use crate::jobs::Output;
use crate::text::Failure;
use document::{
    PageContent, SideDocument, SourceView, compare_pages, open_output, open_source,
    open_source_with_libreoffice,
};
use page_view::Pan;

pub const MAX_PREVIEW_JOBS: usize = 2;
const MAX_CACHED_BYTES: usize = 96 * 1024 * 1024;
const MAX_CACHED_PAGES: usize = 24;
/// Free space around a page inside its pane.
pub const PAGE_MARGIN: f32 = 16.0;
/// Logical pixels per point at 100 percent.
const PIXELS_PER_POINT: f32 = 96.0 / 72.0;
const ZOOM_STEPS: [u16; 9] = [25, 50, 75, 100, 125, 150, 200, 250, 300];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Side {
    Source,
    Output,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panes {
    Source,
    Output,
    Both,
}

impl Panes {
    pub fn shows(self, side: Side) -> bool {
        match self {
            Self::Both => true,
            Self::Source => side == Side::Source,
            Self::Output => side == Side::Output,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zoom {
    FitWidth,
    FitPage,
    Percent(u16),
}

/// The queue item on display. A new `revision` means its output was written again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub item: usize,
    pub source: PathBuf,
    pub output: Option<Output>,
    pub revision: u32,
}

#[derive(Debug, Clone)]
pub enum SideState {
    /// There is nothing to open, for example no UDF yet.
    Absent,
    Wanted,
    Loading,
    Ready(Arc<SideDocument>),
    NoRenderer(SourceFormat),
    Failed(Failure),
}

impl SideState {
    pub fn document(&self) -> Option<&Arc<SideDocument>> {
        match self {
            Self::Ready(document) => Some(document),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PageKey {
    pub side: Side,
    pub page: usize,
    /// Longest edge in physical pixels; zero for drawings that do not depend on it.
    pub px: u32,
}

/// A piece of blocking work with everything it needs.
#[derive(Debug)]
pub struct Job {
    session: u64,
    ticket: u64,
    work: Work,
}

#[derive(Debug)]
enum Work {
    OpenSource(PathBuf),
    OpenOutput(Output, Arc<AtomicBool>),
    Draw(PageKey, Arc<SideDocument>),
    Compare(usize, Arc<SideDocument>, Arc<SideDocument>),
    RenderOffice(PathBuf, Arc<AtomicBool>),
}

#[derive(Debug, Clone)]
pub struct Finished {
    session: u64,
    ticket: u64,
    outcome: Outcome,
}

#[derive(Debug, Clone)]
enum Outcome {
    Source(Result<SourceView, Failure>),
    Output(Result<Arc<SideDocument>, Failure>),
    Drawn(PageKey, Result<Arc<PageContent>, Failure>),
    Compared(usize, Result<PageComparison, Failure>),
    Office(Result<Arc<SideDocument>, Failure>),
}

impl Job {
    /// Blocks. Must run on a background thread.
    pub fn run(self, limits: &SecurityLimits) -> Finished {
        let outcome = match self.work {
            Work::OpenSource(path) => Outcome::Source(open_source(&path, limits)),
            Work::OpenOutput(path, cancel) => Outcome::Output(open_output(&path, limits, &cancel)),
            Work::Draw(key, document) => {
                let px = if key.px == 0 { PREVIEW_MAX_PX } else { key.px };
                let drawn = document.draw_page(key.page, px, limits);
                Outcome::Drawn(key, drawn.map(Arc::new))
            }
            Work::Compare(page, source, output) => {
                Outcome::Compared(page, compare_pages(&source, &output, page, limits))
            }
            Work::RenderOffice(path, cancel) => {
                Outcome::Office(open_source_with_libreoffice(&path, limits, &cancel))
            }
        };
        Finished {
            session: self.session,
            ticket: self.ticket,
            outcome,
        }
    }

    /// Identifies the job after it was handed to a thread.
    pub fn receipt(&self) -> Receipt {
        Receipt {
            session: self.session,
            ticket: self.ticket,
            subject: match &self.work {
                Work::OpenSource(_) => Subject::Source,
                Work::OpenOutput(..) => Subject::Output,
                Work::Draw(key, _) => Subject::Page(*key),
                Work::Compare(page, ..) => Subject::Comparison(*page),
                Work::RenderOffice(..) => Subject::Office,
            },
        }
    }
}

#[derive(Debug)]
pub struct Receipt {
    session: u64,
    ticket: u64,
    subject: Subject,
}

#[derive(Debug)]
enum Subject {
    Source,
    Output,
    Page(PageKey),
    Comparison(usize),
    Office,
}

impl Receipt {
    /// The result to report when [`Job::run`] itself broke down.
    pub fn failed(self, failure: Failure) -> Finished {
        Finished {
            session: self.session,
            ticket: self.ticket,
            outcome: match self.subject {
                Subject::Source => Outcome::Source(Err(failure)),
                Subject::Output => Outcome::Output(Err(failure)),
                Subject::Page(key) => Outcome::Drawn(key, Err(failure)),
                Subject::Comparison(page) => Outcome::Compared(page, Err(failure)),
                Subject::Office => Outcome::Office(Err(failure)),
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Running {
    Open,
    Draw(PageKey),
    Compare(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfficeRender {
    Idle,
    Running,
}

pub struct Preview {
    session: u64,
    next_ticket: u64,
    running: BTreeMap<u64, (u64, Running)>,
    /// Tickets of LibreOffice exports, also of abandoned ones that have not stopped yet.
    office_running: BTreeMap<u64, u64>,
    cancel: Arc<AtomicBool>,
    target: Option<Target>,
    source: SideState,
    output: SideState,
    office_failure: Option<Failure>,
    /// `None` until the reader picks one; then the choice stays.
    panes: Option<Panes>,
    default_panes: Panes,
    page: usize,
    pan: Pan,
    zoom: Zoom,
    pane_size: Size,
    window_scale: f32,
    cache: PageCache,
    failed_pages: BTreeMap<(Side, usize), Failure>,
    comparisons: BTreeMap<usize, Option<PageComparison>>,
}

impl Default for Preview {
    fn default() -> Self {
        Self {
            session: 0,
            next_ticket: 0,
            running: BTreeMap::new(),
            office_running: BTreeMap::new(),
            cancel: Arc::default(),
            target: None,
            source: SideState::Absent,
            output: SideState::Absent,
            office_failure: None,
            panes: None,
            default_panes: Panes::Output,
            page: 0,
            pan: Pan::default(),
            zoom: Zoom::FitWidth,
            pane_size: Size::ZERO,
            window_scale: 1.0,
            cache: PageCache::default(),
            failed_pages: BTreeMap::new(),
            comparisons: BTreeMap::new(),
        }
    }
}

impl Preview {
    /// Points the preview at a queue item. Work for the previous item is abandoned.
    pub fn show(&mut self, target: Option<Target>) {
        if self.target == target {
            return;
        }
        let same_source = match (&self.target, &target) {
            (Some(old), Some(new)) => old.item == new.item && old.source == new.source,
            _ => false,
        };
        if !same_source {
            self.source = match &target {
                Some(_) => SideState::Wanted,
                None => SideState::Absent,
            };
            self.office_failure = None;
            self.page = 0;
            self.pan = Pan::default();
            self.abandon_session();
            self.cache = PageCache::default();
            self.failed_pages.clear();
        } else {
            // A replaced or invalidated output can still have jobs in flight. They must
            // not re-populate the cache, comparison or pages for its successor.
            if self.target.as_ref().is_some_and(|old| old.output.is_some()) {
                self.abandon_session();
                if matches!(self.source, SideState::Loading) {
                    self.source = SideState::Wanted;
                }
            }
            self.cache.forget_side(Side::Output);
            self.failed_pages
                .retain(|(side, _), _| *side == Side::Source);
        }
        self.output = match &target {
            Some(Target {
                output: Some(_), ..
            }) => SideState::Wanted,
            _ => SideState::Absent,
        };
        self.comparisons.clear();
        self.target = target;
        self.clamp_page();
    }

    fn abandon_session(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.cancel = Arc::default();
        self.session += 1;
    }

    /// Stops everything that can be stopped, for closing the window.
    pub fn shut_down(&mut self) {
        self.show(None);
    }

    /// LibreOffice exports own temporary directories, so the application waits for them.
    pub fn owns_temporary_files(&self) -> bool {
        !self.office_running.is_empty()
    }

    #[cfg(test)]
    pub fn target_item(&self) -> Option<usize> {
        self.target.as_ref().map(|t| t.item)
    }

    /// A visible side is still being read, so its number of pages is unknown.
    pub fn is_opening(&self) -> bool {
        self.visible_sides()
            .any(|s| matches!(self.side(s), SideState::Wanted | SideState::Loading))
    }

    pub fn side(&self, side: Side) -> &SideState {
        match side {
            Side::Source => &self.source,
            Side::Output => &self.output,
        }
    }

    pub fn panes(&self) -> Panes {
        if matches!(self.output, SideState::Absent) {
            return Panes::Source;
        }
        match self.panes {
            Some(panes) => panes,
            None => self.default_panes,
        }
    }

    pub fn choose_panes(&mut self, panes: Panes) {
        self.panes = Some(panes);
        self.clamp_page();
    }

    /// What to show while the reader has not chosen; depends on the window width.
    pub fn set_default_panes(&mut self, panes: Panes) {
        self.default_panes = panes;
        self.clamp_page();
    }

    pub fn page(&self) -> usize {
        self.page
    }

    /// Pages that can be reached: the longer of the visible sides.
    pub fn page_count(&self) -> usize {
        self.visible_sides()
            .filter_map(|s| self.side(s).document())
            .map(|d| d.page_count())
            .max()
            .unwrap_or(0)
    }

    fn visible_sides(&self) -> impl Iterator<Item = Side> + use<> {
        let panes = self.panes();
        [Side::Source, Side::Output]
            .into_iter()
            .filter(move |s| panes.shows(*s))
    }

    /// Returns whether the page changed.
    pub fn go_to(&mut self, page: usize) -> bool {
        let page = page.min(self.page_count().saturating_sub(1));
        let changed = page != self.page;
        if changed {
            self.page = page;
            self.pan.y = 0.0;
        }
        changed
    }

    /// Turns one page with the wheel. Going back lands at the end of the previous page.
    pub fn turn(&mut self, forward: bool) {
        let page = if forward {
            self.page + 1
        } else {
            self.page.saturating_sub(1)
        };
        if self.go_to(page) && !forward {
            self.pan.y = 1.0;
        }
    }

    pub fn pan(&self) -> Pan {
        self.pan
    }

    pub fn set_pan(&mut self, pan: Pan) {
        self.pan = pan;
    }

    fn clamp_page(&mut self) {
        if self.page_count() > 0 {
            self.go_to(self.page);
        }
    }

    pub fn zoom(&self) -> Zoom {
        self.zoom
    }

    pub fn set_zoom(&mut self, zoom: Zoom) {
        self.zoom = zoom;
    }

    /// Moves to the next larger or smaller step, starting from what is on screen.
    pub fn step_zoom(&mut self, larger: bool) {
        if let Some(step) = self.next_zoom(larger) {
            self.zoom = Zoom::Percent(step);
        }
    }

    pub fn next_zoom(&self, larger: bool) -> Option<u16> {
        let current = f32::from(self.zoom_percent());
        let next = if larger {
            ZOOM_STEPS.iter().find(|s| f32::from(**s) > current + 1.0)
        } else {
            ZOOM_STEPS
                .iter()
                .rev()
                .find(|s| f32::from(**s) < current - 1.0)
        };
        next.copied()
    }

    pub fn zoom_percent(&self) -> u16 {
        if let Zoom::Percent(percent) = self.zoom {
            return percent;
        }
        self.visible_sides()
            .find_map(|s| self.scale(s))
            .map_or(100, |scale| {
                (scale / PIXELS_PER_POINT * 100.0).round().clamp(1.0, 999.0) as u16
            })
    }

    pub fn set_pane_size(&mut self, size: Size) {
        self.pane_size = size;
    }

    pub fn set_window_scale(&mut self, scale: f32) {
        if scale.is_finite() {
            self.window_scale = scale.clamp(0.5, 4.0);
        }
    }

    /// Logical pixels per point for the current page of one side.
    fn scale(&self, side: Side) -> Option<f32> {
        let (width, height) = self.side(side).document()?.page_size_pt(self.page)?;
        let room = |edge: f32| (edge - 2.0 * PAGE_MARGIN).max(40.0);
        if self.pane_size.width <= 0.0 {
            return None;
        }
        let scale = match self.zoom {
            Zoom::FitWidth => room(self.pane_size.width) / width,
            Zoom::FitPage => {
                (room(self.pane_size.width) / width).min(room(self.pane_size.height) / height)
            }
            Zoom::Percent(percent) => PIXELS_PER_POINT * f32::from(percent) / 100.0,
        };
        // A page may claim any size; the drawing surface may not.
        Some(scale.min(10_000.0 / width.max(height)))
    }

    /// Size of the current page on screen, in whole logical pixels.
    pub fn page_size(&self, side: Side) -> Option<Size> {
        let (width, height) = self.side(side).document()?.page_size_pt(self.page)?;
        let scale = self.scale(side)?;
        Some(Size::new(
            (width * scale).round().max(1.0),
            (height * scale).round().max(1.0),
        ))
    }

    fn key(&self, side: Side, page: usize) -> Option<PageKey> {
        let document = self.side(side).document()?;
        if page >= document.page_count() {
            return None;
        }
        let px = if document.is_resolution_dependent() {
            let (width, height) = document.page_size_pt(page)?;
            let longest = width.max(height) * self.scale(side)? * self.window_scale;
            (longest.round() as u32).clamp(240, PREVIEW_DETAIL_MAX_PX)
        } else {
            self.scale(side)?;
            0
        };
        Some(PageKey { side, page, px })
    }

    /// The best drawing available right now. It may have another resolution than wanted while the
    /// sharp one is still being prepared.
    pub fn drawing(&self, side: Side) -> Option<&Arc<PageContent>> {
        self.cache.any_resolution(side, self.page)
    }

    pub fn page_failure(&self, side: Side) -> Option<&Failure> {
        self.failed_pages.get(&(side, self.page))
    }

    /// `None` while unknown, `Some(None)` when the comparison itself failed.
    pub fn comparison(&self) -> Option<Option<&PageComparison>> {
        self.comparisons.get(&self.page).map(Option::as_ref)
    }

    /// Both sides are pictures of pages, so their pixels can be compared.
    pub fn is_comparable(&self) -> bool {
        match (self.source.document(), self.output.document()) {
            (Some(a), Some(b)) => a.has_page_images() && b.has_page_images(),
            _ => false,
        }
    }

    pub fn office_render(&self) -> OfficeRender {
        if self.office_running.values().any(|s| *s == self.session) {
            OfficeRender::Running
        } else {
            OfficeRender::Idle
        }
    }

    pub fn office_failure(&self) -> Option<&Failure> {
        self.office_failure.as_ref()
    }

    /// Starts a LibreOffice export of the source. One at a time, abandoned ones included.
    pub fn render_with_office(&mut self) -> Option<Job> {
        let target = self.target.as_ref()?;
        let SideState::NoRenderer(format) = self.source else {
            return None;
        };
        if !self.office_running.is_empty()
            || format_capabilities(format).visual != ModeSupport::NeedsLibreOffice
        {
            return None;
        }
        let work = Work::RenderOffice(target.source.clone(), self.cancel.clone());
        self.office_failure = None;
        let ticket = self.ticket();
        self.office_running.insert(ticket, self.session);
        Some(Job {
            session: self.session,
            ticket,
            work,
        })
    }

    /// Stops the running export but keeps everything that is already open.
    pub fn cancel_office_render(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.cancel = Arc::default();
        // The output may have been loading under the same flag; it has to start again.
        if matches!(self.output, SideState::Loading) {
            self.output = SideState::Wanted;
        }
        for session in self.office_running.values_mut() {
            *session = u64::MAX;
        }
    }

    fn ticket(&mut self) -> u64 {
        self.next_ticket += 1;
        self.next_ticket
    }

    /// Hands out the most useful work that fits into the free slots.
    pub fn next_jobs(&mut self) -> Vec<Job> {
        let mut jobs = Vec::new();
        while self.running.len() < MAX_PREVIEW_JOBS {
            let Some((running, work)) = self.next_work() else {
                break;
            };
            let ticket = self.ticket();
            self.running.insert(ticket, (self.session, running));
            jobs.push(Job {
                session: self.session,
                ticket,
                work,
            });
        }
        jobs
    }

    fn next_work(&mut self) -> Option<(Running, Work)> {
        let target = self.target.as_ref()?;
        if matches!(self.source, SideState::Wanted) {
            self.source = SideState::Loading;
            return Some((Running::Open, Work::OpenSource(target.source.clone())));
        }
        if matches!(self.output, SideState::Wanted)
            && let Some(output) = &target.output
        {
            self.output = SideState::Loading;
            return Some((
                Running::Open,
                Work::OpenOutput(output.clone(), self.cancel.clone()),
            ));
        }
        self.page_work(self.page)
            .or_else(|| self.compare_work())
            .or_else(|| self.page_work(self.page + 1))
    }

    fn is_running(&self, wanted: Running) -> bool {
        self.running
            .values()
            .any(|(session, running)| *session == self.session && *running == wanted)
    }

    fn page_work(&self, page: usize) -> Option<(Running, Work)> {
        self.visible_sides().find_map(|side| {
            let key = self.key(side, page)?;
            let pending = self.cache.contains(&key)
                || self.is_running(Running::Draw(key))
                || self.failed_pages.contains_key(&(side, page));
            let document = self.side(side).document()?;
            (!pending).then(|| (Running::Draw(key), Work::Draw(key, document.clone())))
        })
    }

    fn compare_work(&self) -> Option<(Running, Work)> {
        if !self.is_comparable()
            || self.comparisons.contains_key(&self.page)
            || self.is_running(Running::Compare(self.page))
        {
            return None;
        }
        let (source, output) = (self.source.document()?, self.output.document()?);
        (self.page < source.page_count().min(output.page_count())).then(|| {
            (
                Running::Compare(self.page),
                Work::Compare(self.page, source.clone(), output.clone()),
            )
        })
    }

    /// Takes the result of a job. Results of an abandoned session only free their slot.
    pub fn finish(&mut self, finished: Finished) {
        let office_session = self.office_running.remove(&finished.ticket);
        self.running.remove(&finished.ticket);
        if finished.session != self.session {
            return;
        }
        match finished.outcome {
            Outcome::Source(result) => {
                self.source = match result {
                    Ok(SourceView::Pages(document)) => SideState::Ready(document),
                    Ok(SourceView::NoRenderer(format)) => SideState::NoRenderer(format),
                    Err(failure) => SideState::Failed(failure),
                };
            }
            Outcome::Output(result) => {
                // A reload may already be wanted because the file was written again.
                if matches!(self.output, SideState::Loading) {
                    self.output = match result {
                        Ok(document) => SideState::Ready(document),
                        Err(failure) => SideState::Failed(failure),
                    };
                }
            }
            Outcome::Drawn(key, Ok(content)) => {
                let visible = self.page;
                self.cache.insert(key, content, visible);
            }
            Outcome::Drawn(key, Err(failure)) => {
                self.failed_pages.insert((key.side, key.page), failure);
            }
            Outcome::Compared(page, result) => {
                self.comparisons.insert(page, result.ok());
            }
            Outcome::Office(result) if office_session == Some(self.session) => match result {
                Ok(document) => self.source = SideState::Ready(document),
                Err(failure) => self.office_failure = Some(failure),
            },
            Outcome::Office(_) => {}
        }
        self.clamp_page();
    }
}

/// Recently drawn pages, bounded by memory and by number.
#[derive(Default)]
struct PageCache {
    /// Oldest first.
    entries: Vec<(PageKey, Arc<PageContent>)>,
}

impl PageCache {
    fn contains(&self, key: &PageKey) -> bool {
        self.entries.iter().any(|(k, _)| k == key)
    }

    fn any_resolution(&self, side: Side, page: usize) -> Option<&Arc<PageContent>> {
        self.entries
            .iter()
            .find(|(k, _)| k.side == side && k.page == page)
            .map(|(_, content)| content)
    }

    fn bytes(&self) -> usize {
        self.entries.iter().map(|(_, c)| c.bytes).sum()
    }

    /// A new drawing replaces the same page in other resolutions. The pages furthest from the
    /// visible one are dropped first.
    fn insert(&mut self, key: PageKey, content: Arc<PageContent>, visible_page: usize) {
        self.entries
            .retain(|(k, _)| k.side != key.side || k.page != key.page);
        self.entries.push((key, content));
        while self.entries.len() > MAX_CACHED_PAGES || self.bytes() > MAX_CACHED_BYTES {
            let furthest = self
                .entries
                .iter()
                .enumerate()
                .filter(|(_, (k, _))| k.page != visible_page)
                .max_by_key(|(_, (k, _))| k.page.abs_diff(visible_page))
                .map(|(index, _)| index);
            let Some(index) = furthest else { break };
            self.entries.remove(index);
        }
    }

    fn forget_side(&mut self, side: Side) {
        self.entries.retain(|(k, _)| k.side != side);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use document::tests::{page_image_document, png, write_udf};
    use std::path::Path;

    fn target(item: usize, source: &Path, output: Option<&Path>) -> Option<Target> {
        Some(Target {
            item,
            source: source.to_path_buf(),
            output: output.map(Output::from_fixture),
            revision: 0,
        })
    }

    /// Runs everything the preview asks for, checking the slot limit on the way.
    fn settle(preview: &mut Preview) -> usize {
        let limits = SecurityLimits::default();
        let mut waiting = std::collections::VecDeque::new();
        let mut total = 0;
        loop {
            waiting.extend(preview.next_jobs());
            assert!(waiting.len() <= MAX_PREVIEW_JOBS);
            let Some(job) = waiting.pop_front() else {
                return total;
            };
            preview.finish(job.run(&limits));
            total += 1;
            assert!(total < 500, "the preview never settles");
        }
    }

    struct Fixture {
        _dir: tempfile::TempDir,
        source: PathBuf,
        output: PathBuf,
    }

    fn fixture(pages: usize) -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let shades: Vec<u8> = (0..pages).map(|i| (i % 200) as u8).collect();
        let output = write_udf(dir.path(), "b.udf", &page_image_document(&shades));
        let source = dir.path().join("b.png");
        std::fs::write(&source, png(120, 181, 0)).unwrap();
        Fixture {
            _dir: dir,
            source,
            output,
        }
    }

    fn open(f: &Fixture) -> Preview {
        let mut preview = Preview::default();
        preview.set_pane_size(Size::new(400.0, 600.0));
        preview.choose_panes(Panes::Both);
        preview.show(target(1, &f.source, Some(&f.output)));
        settle(&mut preview);
        preview
    }

    #[test]
    fn both_sides_open_draw_and_get_compared() {
        let preview = open(&fixture(2));
        assert_eq!(preview.page_count(), 2);
        assert!(preview.drawing(Side::Source).is_some());
        assert!(preview.drawing(Side::Output).is_some());
        assert!(preview.is_comparable());
        assert!(matches!(
            preview.comparison(),
            Some(Some(PageComparison::Compared { .. }))
        ));
        let size = preview.page_size(Side::Output).unwrap();
        assert_eq!(size.width, 400.0 - 2.0 * PAGE_MARGIN);
    }

    #[test]
    fn page_navigation_stays_inside_the_document() {
        let mut preview = open(&fixture(3));
        assert!(!preview.go_to(0));
        assert!(preview.go_to(usize::MAX));
        assert_eq!(preview.page(), 2);
        settle(&mut preview);
        // The source has a single page, so only the output has something to show here.
        assert!(preview.drawing(Side::Output).is_some());
        assert!(preview.drawing(Side::Source).is_none());
        assert!(preview.comparison().is_none());
        preview.choose_panes(Panes::Source);
        assert_eq!((preview.page(), preview.page_count()), (0, 1));
    }

    #[test]
    fn turning_back_lands_at_the_end_of_the_previous_page() {
        let mut preview = open(&fixture(3));
        preview.set_pan(Pan { x: 0.0, y: 1.0 });
        preview.turn(true);
        assert_eq!((preview.page(), preview.pan().y), (1, 0.0));
        preview.turn(false);
        assert_eq!((preview.page(), preview.pan().y), (0, 1.0));
        preview.turn(false);
        assert_eq!(preview.page(), 0);
    }

    #[test]
    fn a_long_document_never_fills_the_cache() {
        let mut preview = open(&fixture(60));
        for page in 0..60 {
            preview.go_to(page);
            settle(&mut preview);
            assert!(preview.drawing(Side::Output).is_some(), "page {page}");
            assert!(preview.cache.entries.len() <= MAX_CACHED_PAGES);
        }

        let mut cache = PageCache::default();
        let heavy = |bytes| {
            Arc::new(PageContent {
                drawing: document::Drawing::Raster {
                    width: 1.0,
                    height: 1.0,
                    tiles: Vec::new(),
                },
                bytes,
            })
        };
        let key = |page| PageKey {
            side: Side::Output,
            page,
            px: 3000,
        };
        for page in 0..10 {
            cache.insert(key(page), heavy(25 * 1024 * 1024), page);
            assert!(cache.bytes() <= MAX_CACHED_BYTES);
            assert!(cache.contains(&key(page)));
        }
        // The page on screen stays even when it alone is above the budget.
        cache.insert(key(3), heavy(MAX_CACHED_BYTES + 1), 3);
        assert_eq!(cache.entries.len(), 1);
    }

    #[test]
    fn turning_pages_quickly_does_not_pile_up_work() {
        let mut preview = open(&fixture(40));
        let limits = SecurityLimits::default();
        let mut started = Vec::new();
        for page in 5..40 {
            preview.go_to(page);
            started.extend(preview.next_jobs());
        }
        assert_eq!(started.len(), MAX_PREVIEW_JOBS);
        for job in started {
            preview.finish(job.run(&limits));
        }
        settle(&mut preview);
        assert_eq!(preview.page(), 39);
        assert!(preview.drawing(Side::Output).is_some());
    }

    #[test]
    fn results_for_a_previous_document_are_ignored() {
        let f = fixture(2);
        let mut preview = Preview::default();
        preview.set_pane_size(Size::new(400.0, 600.0));
        preview.show(target(1, &f.source, Some(&f.output)));
        let stale = preview.next_jobs();
        assert_eq!(stale.len(), 2);

        preview.show(target(2, Path::new("/nonexistent/x.pdf"), None));
        assert!(preview.next_jobs().is_empty(), "both slots are still busy");
        for job in stale {
            preview.finish(job.run(&SecurityLimits::default()));
        }
        assert!(matches!(preview.side(Side::Source), SideState::Wanted));
        settle(&mut preview);
        assert!(matches!(preview.side(Side::Source), SideState::Failed(_)));
        assert!(matches!(preview.side(Side::Output), SideState::Absent));
    }

    #[test]
    fn a_new_output_reloads_only_the_output() {
        let f = fixture(1);
        let mut preview = Preview::default();
        preview.set_pane_size(Size::new(400.0, 600.0));
        preview.show(target(1, &f.source, None));
        settle(&mut preview);
        assert_eq!(preview.panes(), Panes::Source);
        assert!(preview.drawing(Side::Source).is_some());

        preview.show(target(1, &f.source, Some(&f.output)));
        assert!(preview.drawing(Side::Source).is_some());
        assert_eq!(preview.panes(), Panes::Output);
        settle(&mut preview);
        assert!(preview.drawing(Side::Output).is_some());
    }

    #[test]
    fn a_replaced_output_cannot_restore_an_old_draw_in_flight() {
        let f = fixture(3);
        let mut preview = open(&f);
        preview.choose_panes(Panes::Output);
        preview.go_to(2);
        let drawing = preview.next_jobs().pop().unwrap();
        assert!(matches!(
            drawing.work,
            Work::Draw(
                PageKey {
                    side: Side::Output,
                    ..
                },
                _
            )
        ));
        preview.show(target(1, &f.source, None));
        assert_eq!(preview.panes(), Panes::Source);
        assert_eq!(preview.page(), 0);
        let newer = write_udf(f._dir.path(), "new.udf", &page_image_document(&[64]));
        preview.show(target(1, &f.source, Some(&newer)));
        preview.finish(drawing.run(&SecurityLimits::default()));
        assert!(
            !preview
                .cache
                .entries
                .iter()
                .any(|(key, _)| key.side == Side::Output)
        );
        settle(&mut preview);
        assert_eq!(preview.panes(), Panes::Output);
        assert_eq!(preview.page_count(), 1);
        assert!(preview.drawing(Side::Output).is_some());
    }

    #[test]
    fn zoom_steps_start_from_what_is_on_screen() {
        let mut preview = open(&fixture(1));
        preview.choose_panes(Panes::Output);
        let fitted = preview.zoom_percent();
        assert!(fitted > 25 && fitted < 100, "{fitted}");
        preview.step_zoom(true);
        let Zoom::Percent(first) = preview.zoom() else {
            panic!("a step leaves the fitted mode");
        };
        assert!(first > fitted);
        for _ in 0..20 {
            preview.step_zoom(true);
        }
        assert_eq!(preview.zoom(), Zoom::Percent(300));
        settle(&mut preview);
        let key = preview.key(Side::Output, 0).unwrap();
        assert!(key.px > PREVIEW_MAX_PX && key.px <= PREVIEW_DETAIL_MAX_PX);
        for _ in 0..20 {
            preview.step_zoom(false);
        }
        assert_eq!(preview.zoom(), Zoom::Percent(25));
        preview.set_zoom(Zoom::FitPage);
        let size = preview.page_size(Side::Output).unwrap();
        assert!(size.width <= 400.0 && size.height <= 600.0);
    }

    #[test]
    fn no_office_job_for_plain_text_or_pages_without_a_pdf_preview() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("a.txt");
        std::fs::write(&source, "Sentetik").unwrap();
        let mut preview = Preview::default();
        preview.show(target(1, &source, None));
        settle(&mut preview);
        assert!(matches!(
            preview.side(Side::Source),
            SideState::NoRenderer(SourceFormat::Txt)
        ));
        assert!(preview.render_with_office().is_none());
        preview.source = SideState::NoRenderer(SourceFormat::Pages);
        assert!(preview.render_with_office().is_none());
        assert!(!preview.owns_temporary_files());
    }

    #[test]
    fn office_export_is_offered_once_and_can_be_cancelled() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("a.rtf");
        std::fs::write(&source, br"{\rtf1\ansi Sentetik\par}").unwrap();
        let mut preview = Preview::default();
        preview.show(target(1, &source, None));
        settle(&mut preview);
        assert!(matches!(
            preview.side(Side::Source),
            SideState::NoRenderer(SourceFormat::Rtf)
        ));

        let job = preview.render_with_office().unwrap();
        assert!(preview.render_with_office().is_none());
        assert_eq!(preview.office_render(), OfficeRender::Running);
        let Work::RenderOffice(_, cancel) = &job.work else {
            panic!("expected an office job");
        };
        let cancel = cancel.clone();
        preview.cancel_office_render();
        assert!(cancel.load(Ordering::Relaxed));
        assert_eq!(preview.office_render(), OfficeRender::Idle);
        assert!(preview.owns_temporary_files());

        let failure = Failure::new(crate::text::FailureKind::OfficeFailed);
        preview.finish(job.receipt().failed(failure));
        assert!(!preview.owns_temporary_files());
        assert!(
            preview.office_failure().is_none(),
            "cancelling is no failure"
        );
    }
}
