use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use udfora_core::Locale;

use crate::exit;
use crate::output::{Output, pick};

/// Returns the flag the engine polls. The first Ctrl+C (or a request to end the process) raises
/// it, so the running conversion stops by itself and removes its temporary files.
pub fn install_handler(out: Output) -> Arc<AtomicBool> {
    let flag = Arc::new(AtomicBool::new(false));
    let raised = Arc::clone(&flag);
    let locale = out.locale;
    let installed = ctrlc::set_handler(move || {
        if raised.swap(true, Ordering::SeqCst) {
            std::process::exit(i32::from(exit::CANCELLED));
        }
        let _ = writeln!(std::io::stderr().lock(), "{}", stopping_message(locale));
    });
    if installed.is_err() {
        out.note(pick(
            locale,
            "Uyarı: Ctrl+C yakalanamıyor; iptal ederseniz geçici dosyalar kalabilir.",
            "Warning: Ctrl+C cannot be handled here; cancelling may leave temporary files behind.",
        ));
    }
    flag
}

fn stopping_message(locale: Locale) -> &'static str {
    pick(
        locale,
        "\nİptal ediliyor ve geçici dosyalar siliniyor. Beklemeden çıkmak için yeniden Ctrl+C'ye basın.",
        "\nCancelling and removing temporary files. Press Ctrl+C again to quit without waiting.",
    )
}
