//! The list of documents and the state each of them is in.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use udfora_convert::ConversionRecommendation;
use udfora_core::default_output_path;

use crate::jobs::{ConversionOutcome, ConversionRequest, Output, Report};
use crate::preferences::{MAX_ACTIVE, Preferences};
use crate::text::{Failure, FailureKind, ModeChoice};

#[derive(Debug, Clone)]
pub enum Status {
    Ready,
    Queued(ConversionRequest),
    Converting {
        cancelling: bool,
    },
    Completed(Arc<Report>),
    /// Converted, failed validation, not written.
    Refused(Arc<Report>),
    Failed(Failure),
    Cancelled,
    /// Can never be converted, for example because of its format.
    Rejected(Failure),
}

/// What Udfora knows about a document before converting it.
#[derive(Debug, Clone)]
pub enum Insight {
    Unknown,
    Looking,
    /// A legacy binary needs LibreOffice. Opening it waits for an explicit conversion.
    Deferred,
    Known(Arc<ConversionRecommendation>),
    Unclear(Failure),
}

#[derive(Debug, Clone)]
pub struct Item {
    pub id: usize,
    pub path: PathBuf,
    pub name: String,
    pub bytes: u64,
    pub status: Status,
    pub insight: Insight,
    /// Grows with every written output.
    pub revision: u32,
    last_mode: ModeChoice,
}

impl Item {
    pub fn report(&self) -> Option<&Arc<Report>> {
        match &self.status {
            Status::Completed(report) | Status::Refused(report) => Some(report),
            _ => None,
        }
    }

    pub fn written_output(&self) -> Option<&Output> {
        match &self.status {
            Status::Completed(report) => report.output.as_ref(),
            _ => None,
        }
    }

    pub fn is_busy(&self) -> bool {
        matches!(self.status, Status::Queued(_) | Status::Converting { .. })
    }

    fn enqueue(&mut self, mode: ModeChoice, prefs: &Preferences, new_name: bool) {
        let output = prefs.output_folder.as_ref().map(|directory| {
            let path = default_output_path(&self.path);
            directory.join(path.file_name().unwrap_or_default())
        });
        self.last_mode = mode;
        self.status = Status::Queued(ConversionRequest {
            input: self.path.clone(),
            output,
            mode,
            dpi: prefs.dpi,
            number_copies: new_name || prefs.number_copies,
            cancel: Arc::default(),
        });
    }

    /// Whether the main button may pick it up again after everything new is done.
    fn is_repeatable(&self) -> bool {
        matches!(
            self.status,
            Status::Failed(_) | Status::Cancelled | Status::Refused(_)
        )
    }
}

#[derive(Default)]
pub struct Queue {
    items: Vec<Item>,
    next_id: usize,
    /// Conversions that own a thread right now. A removed document stays here until it stopped.
    active: BTreeMap<usize, Running>,
}

struct Running {
    target: PathBuf,
    cancel: Arc<AtomicBool>,
}

/// What the main button would do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NextStep {
    Convert(usize),
    Repeat(usize),
    Nothing,
}

impl Queue {
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn get(&self, id: usize) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    fn get_mut(&mut self, id: usize) -> Option<&mut Item> {
        self.items.iter_mut().find(|i| i.id == id)
    }

    /// Adds documents and returns the id of the first one, also if it was in the list already.
    pub fn add(&mut self, paths: impl IntoIterator<Item = PathBuf>) -> Option<usize> {
        let mut first = None;
        for path in paths {
            let path = std::path::absolute(&path).unwrap_or(path);
            let known = self.items.iter().find(|i| i.path == path).map(|i| i.id);
            let id = known.unwrap_or_else(|| self.push(path));
            first.get_or_insert(id);
        }
        first
    }

    fn push(&mut self, path: PathBuf) -> usize {
        self.next_id += 1;
        let metadata = std::fs::metadata(&path);
        let bytes = metadata.as_ref().map_or(0, std::fs::Metadata::len);
        let status = match rejection(&path, metadata) {
            Some(kind) => Status::Rejected(Failure::new(kind)),
            None => Status::Ready,
        };
        self.items.push(Item {
            id: self.next_id,
            name: path.file_name().map_or_else(
                || path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            ),
            path,
            bytes,
            status,
            insight: Insight::Unknown,
            revision: 0,
            last_mode: ModeChoice::Automatic,
        });
        self.next_id
    }

    /// Removes a document. A running conversion is cancelled and keeps its slot until it stopped.
    /// Returns the neighbour that takes over the selection.
    pub fn remove(&mut self, id: usize) -> Option<usize> {
        let index = self.items.iter().position(|i| i.id == id)?;
        if let Some(running) = self.active.get(&id) {
            running.cancel.store(true, Ordering::Relaxed);
        }
        self.items.remove(index);
        self.items
            .get(index)
            .or_else(|| self.items.last())
            .map(|i| i.id)
    }

    /// The document above or below in the list.
    pub fn neighbour(&self, id: Option<usize>, below: bool) -> Option<usize> {
        let current = id.and_then(|id| self.items.iter().position(|i| i.id == id));
        let index = match (current, below) {
            (None, _) => 0,
            (Some(index), true) => (index + 1).min(self.items.len().saturating_sub(1)),
            (Some(index), false) => index.saturating_sub(1),
        };
        self.items.get(index).map(|i| i.id)
    }

    pub fn next_step(&self) -> NextStep {
        let count = |wanted: fn(&Item) -> bool| self.items.iter().filter(|i| wanted(i)).count();
        let ready = count(|i| matches!(i.status, Status::Ready));
        let repeatable = count(Item::is_repeatable);
        if ready > 0 {
            NextStep::Convert(ready)
        } else if repeatable > 0 && self.busy_count() == 0 {
            NextStep::Repeat(repeatable)
        } else {
            NextStep::Nothing
        }
    }

    pub fn busy_count(&self) -> usize {
        self.items.iter().filter(|i| i.is_busy()).count()
    }

    pub fn converting_count(&self) -> usize {
        let converting = |i: &&Item| matches!(i.status, Status::Converting { .. });
        self.items.iter().filter(converting).count()
    }

    /// Conversions that still run, visible or not.
    pub fn active_count(&self) -> usize {
        self.active.len()
    }

    /// Queues everything new, or everything that did not work out if there is nothing new.
    pub fn request_all(&mut self, mode: ModeChoice, prefs: &Preferences) {
        let step = self.next_step();
        for item in &mut self.items {
            let wanted = match step {
                NextStep::Convert(_) => matches!(item.status, Status::Ready),
                NextStep::Repeat(_) => item.is_repeatable(),
                NextStep::Nothing => false,
            };
            if wanted {
                item.enqueue(mode, prefs, false);
            }
        }
    }

    pub fn request(&mut self, id: usize, mode: ModeChoice, prefs: &Preferences) {
        let Some(item) = self.get_mut(id) else { return };
        if item.is_busy() || matches!(item.status, Status::Rejected(_)) {
            return;
        }
        item.enqueue(mode, prefs, false);
    }

    /// Renaming is not a request to change modes, even if the user has since changed the
    /// mode for the next batch.
    pub fn retry_with_new_name(&mut self, id: usize, prefs: &Preferences) {
        if let Some(item) = self.get_mut(id)
            && matches!(&item.status, Status::Failed(e) if e.kind == FailureKind::OutputExists)
        {
            item.enqueue(item.last_mode, prefs, true);
        }
    }

    /// Hands out as many queued documents as there are free slots.
    pub fn start_next(&mut self, parallelism: usize) -> Vec<(usize, ConversionRequest)> {
        let mut started = Vec::new();
        for item in &mut self.items {
            if self.active.len() >= parallelism.clamp(1, MAX_ACTIVE) {
                break;
            }
            let Status::Queued(request) = &item.status else {
                continue;
            };
            let target = request
                .output
                .clone()
                .unwrap_or_else(|| default_output_path(&item.path));
            // Same-stem files in a shared output folder must see each other's completed
            // writes when choosing numbered names, even with two workers.
            if self.active.values().any(|running| running.target == target) {
                continue;
            }
            self.active.insert(
                item.id,
                Running {
                    target,
                    cancel: request.cancel.clone(),
                },
            );
            started.push((item.id, request.clone()));
            item.status = Status::Converting { cancelling: false };
        }
        started
    }

    pub fn finish(&mut self, id: usize, outcome: ConversionOutcome) {
        self.active.remove(&id);
        let Some(item) = self.get_mut(id) else { return };
        item.status = match outcome {
            ConversionOutcome::Completed(report) => {
                item.revision += 1;
                Status::Completed(report)
            }
            ConversionOutcome::Refused(report) => Status::Refused(report),
            ConversionOutcome::Failed(failure) => Status::Failed(failure),
            ConversionOutcome::Cancelled => Status::Cancelled,
        };
    }

    pub fn cancel(&mut self, id: usize) {
        if let Some(running) = self.active.get(&id) {
            running.cancel.store(true, Ordering::Relaxed);
        }
        if let Some(item) = self.get_mut(id) {
            match item.status {
                Status::Queued(_) => item.status = Status::Cancelled,
                Status::Converting { .. } => item.status = Status::Converting { cancelling: true },
                _ => {}
            }
        }
    }

    pub fn cancel_all(&mut self) {
        let ids: Vec<usize> = self.items.iter().map(|i| i.id).collect();
        for id in ids {
            self.cancel(id);
        }
    }

    pub fn set_insight(&mut self, id: usize, insight: Insight) {
        if let Some(item) = self.get_mut(id) {
            item.insight = insight;
        }
    }

    pub fn forget_recommendations(&mut self) {
        for item in &mut self.items {
            if matches!(item.status, Status::Ready) {
                item.insight = Insight::Unknown;
            }
        }
    }
}

fn rejection(path: &Path, metadata: std::io::Result<std::fs::Metadata>) -> Option<FailureKind> {
    match metadata {
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            return Some(FailureKind::ReadDenied);
        }
        Err(_) => return Some(FailureKind::Missing),
        Ok(metadata) if !metadata.is_file() => return Some(FailureKind::NotAFile),
        Ok(metadata) if metadata.len() == 0 => return Some(FailureKind::Empty),
        Ok(_) => {}
    }
    let extension = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "heic" | "heif" if !cfg!(feature = "heic") => Some(FailureKind::Heic),
        "udf" => Some(FailureKind::AlreadyUdf),
        known if udfora_platform::format_for_extension(known).is_some() => None,
        _ => Some(FailureKind::Unsupported),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queue_with(names: &[&str]) -> (tempfile::TempDir, Queue) {
        let dir = tempfile::tempdir().unwrap();
        let mut queue = Queue::default();
        let paths: Vec<PathBuf> = names
            .iter()
            .map(|name| {
                let path = dir.path().join(name);
                std::fs::write(&path, "x").unwrap();
                path
            })
            .collect();
        queue.add(paths);
        (dir, queue)
    }

    fn ids(queue: &Queue) -> Vec<usize> {
        queue.items().iter().map(|i| i.id).collect()
    }

    fn failed() -> ConversionOutcome {
        ConversionOutcome::Failed(Failure::new(FailureKind::Damaged))
    }

    #[test]
    fn unusable_files_stay_visible_with_a_reason() {
        let (dir, mut queue) = queue_with(&["a.DOCX", "foto.HEIC", "b.udf", "c.exe", "adsiz"]);
        std::fs::write(dir.path().join("bos.pdf"), "").unwrap();
        queue.add([
            dir.path().join("bos.pdf"),
            dir.path().join("yok.pdf"),
            dir.path().to_path_buf(),
        ]);
        let reasons: Vec<Option<FailureKind>> = queue
            .items()
            .iter()
            .map(|i| match &i.status {
                Status::Rejected(failure) => Some(failure.kind),
                _ => None,
            })
            .collect();
        assert_eq!(
            reasons,
            [
                None,
                (!cfg!(feature = "heic")).then_some(FailureKind::Heic),
                Some(FailureKind::AlreadyUdf),
                Some(FailureKind::Unsupported),
                Some(FailureKind::Unsupported),
                Some(FailureKind::Empty),
                Some(FailureKind::Missing),
                Some(FailureKind::NotAFile),
            ]
        );
        let ready = 1 + usize::from(cfg!(feature = "heic"));
        assert_eq!(queue.next_step(), NextStep::Convert(ready));
        queue.request_all(ModeChoice::Automatic, &Preferences::default());
        assert_eq!(queue.start_next(MAX_ACTIVE).len(), ready);
    }

    #[test]
    fn the_same_document_is_listed_once() {
        let (dir, mut queue) = queue_with(&["a.docx"]);
        let first = queue.items()[0].id;
        assert_eq!(queue.add([dir.path().join("a.docx")]), Some(first));
        assert_eq!(queue.items().len(), 1);
    }

    #[test]
    fn at_most_two_conversions_run_and_pressing_convert_twice_changes_nothing() {
        let (_dir, mut queue) = queue_with(&["a.docx", "b.docx", "c.docx", "d.docx"]);
        queue.request_all(ModeChoice::Automatic, &Preferences::default());
        let started = queue.start_next(MAX_ACTIVE);
        assert_eq!(started.len(), MAX_ACTIVE);
        queue.request_all(ModeChoice::Visual, &Preferences::default());
        assert!(queue.start_next(MAX_ACTIVE).is_empty());

        queue.finish(started[0].0, failed());
        let next = queue.start_next(MAX_ACTIVE);
        assert_eq!(next.len(), 1);
        assert_eq!(
            next[0].1.mode,
            ModeChoice::Automatic,
            "the first press counts"
        );
        assert_eq!(queue.active_count(), MAX_ACTIVE);
    }

    #[test]
    fn cancelling_reaches_running_and_waiting_documents() {
        let (_dir, mut queue) = queue_with(&["a.docx", "b.docx", "c.docx"]);
        queue.request_all(ModeChoice::Editable, &Preferences::default());
        let started = queue.start_next(MAX_ACTIVE);
        queue.cancel(started[0].0);
        assert!(started[0].1.cancel.load(Ordering::Relaxed));
        assert!(!started[1].1.cancel.load(Ordering::Relaxed));
        queue.cancel_all();
        assert!(started[1].1.cancel.load(Ordering::Relaxed));
        assert!(matches!(queue.items()[2].status, Status::Cancelled));
        assert!(matches!(
            queue.items()[0].status,
            Status::Converting { cancelling: true }
        ));
        for (id, _) in started {
            queue.finish(id, ConversionOutcome::Cancelled);
        }
        assert_eq!((queue.active_count(), queue.busy_count()), (0, 0));
        assert_eq!(queue.next_step(), NextStep::Repeat(3));
    }

    #[test]
    fn a_removed_document_keeps_its_slot_until_the_conversion_stopped() {
        let (_dir, mut queue) = queue_with(&["a.docx", "b.docx", "c.docx"]);
        queue.request_all(ModeChoice::Automatic, &Preferences::default());
        let started = queue.start_next(MAX_ACTIVE);
        let neighbour = queue.remove(started[0].0);
        assert_eq!(neighbour, Some(started[1].0));
        assert!(started[0].1.cancel.load(Ordering::Relaxed));
        assert!(queue.start_next(MAX_ACTIVE).is_empty());
        queue.finish(started[0].0, ConversionOutcome::Cancelled);
        assert_eq!(queue.start_next(MAX_ACTIVE).len(), 1);
    }

    #[test]
    fn a_new_name_never_replaces_an_existing_output() {
        let (dir, mut queue) = queue_with(&["karar.docx"]);
        std::fs::write(dir.path().join("karar.udf"), "eski").unwrap();
        let id = ids(&queue)[0];
        queue.finish(
            id,
            ConversionOutcome::Failed(Failure::new(FailureKind::OutputExists)),
        );
        queue.retry_with_new_name(id, &Preferences::default());
        let started = queue.start_next(MAX_ACTIVE);
        assert_eq!(
            started[0].1.destination().unwrap(),
            Some(dir.path().join("karar (2).udf"))
        );
        // Asking again while it runs does nothing.
        queue.request(id, ModeChoice::Visual, &Preferences::default());
        assert!(matches!(queue.items()[0].status, Status::Converting { .. }));
    }

    #[test]
    fn the_selection_moves_through_the_list_and_stops_at_its_ends() {
        let (_dir, queue) = queue_with(&["a.docx", "b.docx"]);
        let ids = ids(&queue);
        assert_eq!(queue.neighbour(None, true), Some(ids[0]));
        assert_eq!(queue.neighbour(Some(ids[0]), true), Some(ids[1]));
        assert_eq!(queue.neighbour(Some(ids[1]), true), Some(ids[1]));
        assert_eq!(queue.neighbour(Some(ids[0]), false), Some(ids[0]));
        assert_eq!(Queue::default().neighbour(None, true), None);
    }
}
