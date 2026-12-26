//! Desktop dispatch must honour the user's choice through retries, batches and cancellation.

use std::fs;
use std::sync::atomic::Ordering;

use udfora_core::{ConversionMode, SecurityLimits};

use crate::jobs::{
    ConversionOutcome,
    tests::{docx, pdf_without_text},
};
use crate::preferences::Preferences;
use crate::queue::{Queue, Status};
use crate::text::{FailureKind, ModeChoice};

#[test]
fn retrying_under_another_name_must_not_convert_an_explicit_editable_scan_to_images() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("Örnek.pdf");
    let output = input.with_extension("udf");
    fs::write(&input, pdf_without_text()).unwrap();
    fs::write(&output, "existing").unwrap();
    let mut queue = Queue::default();
    let id = queue.add([input]).unwrap();
    let prefs = Preferences::default();
    queue.request_all(ModeChoice::Editable, &prefs);
    let (_, request) = queue.start_next(1).pop().unwrap();
    queue.finish(id, request.run());
    let item = queue.get(id).unwrap();
    assert!(matches!(&item.status, Status::Failed(e) if e.kind == FailureKind::OutputExists));
    queue.retry_with_new_name(id, &prefs);
    let (_, retry) = queue.start_next(1).pop().unwrap();
    assert_eq!(retry.mode, ModeChoice::Editable);
    assert!(
        matches!(retry.run(), ConversionOutcome::Failed(e) if e.kind == FailureKind::NeedsTextLayer)
    );
    assert_eq!(fs::read(output).unwrap(), b"existing");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
}

#[test]
fn queue_snapshots_destination_and_quality_and_honours_a_single_worker() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Çıktılar");
    fs::create_dir(&folder).unwrap();
    let mut queue = Queue::default();
    for subdir in ["a", "b", "c"] {
        let parent = dir.path().join(subdir);
        fs::create_dir(&parent).unwrap();
        let input = parent.join("Aynı ad.docx");
        fs::write(&input, docx(&[subdir])).unwrap();
        queue.add([input]);
    }
    let mut prefs = Preferences {
        dpi: 300,
        output_folder: Some(folder.canonicalize().unwrap()),
        parallelism: 1,
        number_copies: true,
        ..Preferences::default()
    };
    queue.request_all(ModeChoice::Editable, &prefs);
    let mut started = queue.start_next(prefs.parallelism);
    assert_eq!(started.len(), 1);
    assert!(queue.start_next(prefs.parallelism).is_empty());
    let (id, request) = started.pop().unwrap();
    queue.finish(id, request.run());
    prefs.dpi = 150;
    prefs.output_folder = None;
    prefs.number_copies = false;
    let (id, request) = queue.start_next(prefs.parallelism).pop().unwrap();
    assert_eq!(request.dpi, 300);
    queue.finish(id, request.run());
    let (_, request) = queue.start_next(prefs.parallelism).pop().unwrap();
    queue.cancel_all();
    assert!(request.cancel.load(Ordering::Relaxed));
    assert!(matches!(request.run(), ConversionOutcome::Cancelled));
    for (n, name) in ["Aynı ad.udf", "Aynı ad (2).udf"].into_iter().enumerate() {
        let report = queue.items()[n].report().unwrap();
        assert_eq!(report.mode, ConversionMode::Editable);
        assert_eq!(
            report.output.as_ref().unwrap().path,
            folder.canonicalize().unwrap().join(name)
        );
        let bytes = report
            .output
            .as_ref()
            .unwrap()
            .read(&SecurityLimits::default())
            .unwrap();
        let document = udfora_udf::read_udf_bytes(&bytes, &SecurityLimits::default())
            .unwrap()
            .document;
        assert_eq!(document.plain_text().trim(), ["a", "b"][n]);
    }
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 2);
}

#[test]
fn two_workers_preserve_both_same_stem_files_without_blocking_unrelated_conversions() {
    let dir = tempfile::tempdir().unwrap();
    let mut queue = Queue::default();
    for (name, content) in [
        ("Rapor.docx", docx(&["ilk"])),
        ("Rapor.txt", "ikinci".as_bytes().to_vec()),
        ("Ek.txt", "ek".as_bytes().to_vec()),
    ] {
        let path = dir.path().join(name);
        fs::write(&path, content).unwrap();
        queue.add([path]);
    }
    let prefs = Preferences {
        number_copies: true,
        ..Preferences::default()
    };
    queue.request_all(ModeChoice::Editable, &prefs);
    let mut first = queue.start_next(2);
    assert_eq!(first.len(), 2);
    let (other, req) = first.pop().unwrap();
    assert!(req.input.ends_with("Ek.txt"));
    queue.finish(other, req.run());
    assert!(queue.start_next(2).is_empty());
    let (id, req) = first.pop().unwrap();
    queue.finish(id, req.run());
    let (id, req) = queue.start_next(2).pop().unwrap();
    queue.finish(id, req.run());
    for (item, expected) in queue
        .items()
        .iter()
        .zip(["Rapor.udf", "Rapor (2).udf", "Ek.udf"])
    {
        assert_eq!(
            item.written_output().unwrap().path,
            dir.path().join(expected)
        );
    }
}

#[test]
fn swapped_valid_udf_is_not_shown_or_opened_as_the_verified_result() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("örnek.docx");
    fs::write(&input, docx(&["ilk belge"])).unwrap();
    let ConversionOutcome::Completed(report) =
        crate::jobs::tests::request(input, ModeChoice::Automatic).run()
    else {
        panic!("initial conversion failed")
    };
    let output = report.output.as_ref().unwrap();
    let limits = SecurityLimits::default();
    assert!(output.read(&limits).is_ok());
    let other =
        udfora_convert::convert_bytes(&docx(&["ikinci belge"]), &Default::default()).unwrap();
    fs::write(&output.path, &other.udf_bytes).unwrap();
    assert_eq!(
        output.read(&limits).unwrap_err().kind,
        FailureKind::OutputChanged
    );
}

#[test]
fn stale_output_folder_does_not_redirect_a_document_beside_the_original() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("örnek.docx");
    let folder = dir.path().join("gone");
    let original = docx(&["koru"]);
    fs::write(&input, &original).unwrap();
    let mut queue = Queue::default();
    queue.add([input.clone()]);
    queue.request_all(
        ModeChoice::Automatic,
        &Preferences {
            output_folder: Some(folder.clone()),
            ..Preferences::default()
        },
    );
    let (_, request) = queue.start_next(2).pop().unwrap();
    assert!(
        matches!(request.run(), ConversionOutcome::Failed(e) if e.kind == FailureKind::OutputFolder)
    );
    assert!(!folder.exists());
    assert!(!input.with_extension("udf").exists());
    assert_eq!(fs::read(input).unwrap(), original);
}
