//! Reports a defect in the program without quoting the document.

use std::cell::RefCell;
use std::io::Write;

pub const WORKER_THREAD: &str = "udfora-convert";

thread_local! {
    static LAST_PANIC: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Panic messages can contain the text being processed ("byte index 5 is not a char boundary of
/// ..."), so only the place in the source code is kept. Conversion threads hand it to the report of
/// their file: the engine survives some panics by itself, and those must not look like failures.
pub fn install_hook() {
    std::panic::set_hook(Box::new(|info| {
        let place = info
            .location()
            .map_or_else(String::new, |l| format!("{}:{}", l.file(), l.line()));
        if std::thread::current().name() == Some(WORKER_THREAD) {
            LAST_PANIC.set(Some(place));
        } else {
            let _ = writeln!(std::io::stderr().lock(), "udfora: internal error: {place}");
        }
    }));
}

/// Where the current thread panicked last.
pub fn take_last_place() -> Option<String> {
    LAST_PANIC.take()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crash_report_names_the_place_but_not_the_document_text() {
        install_hook();
        let place = std::thread::Builder::new()
            .name(WORKER_THREAD.to_string())
            .spawn(|| {
                let text = String::from("gizli tanı");
                let caught = std::panic::catch_unwind(|| text[..10].len());
                assert!(caught.is_err());
                take_last_place()
            })
            .unwrap()
            .join()
            .unwrap()
            .unwrap();
        drop(std::panic::take_hook());
        assert!(place.contains("crash.rs:"), "{place}");
        assert!(!place.contains("gizli"));
    }
}
