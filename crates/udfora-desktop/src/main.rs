#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Native Iced desktop application for local, private document conversion to UDF.

mod app;
mod controls;
mod integration;
mod jobs;
mod preferences;
mod preview;
mod queue;
mod text;
mod theme;
mod views;

#[cfg(test)]
#[path = "../../../tests/regression/desktop04.rs"]
mod desktop04;

use std::io::Write;
use std::path::PathBuf;

use app::App;
use iced::{Size, window};

const WINDOW_SIZE: Size = Size::new(1200.0, 700.0);
const MIN_WINDOW_SIZE: Size = Size::new(620.0, 460.0);

fn app_icon() -> Option<window::Icon> {
    let icon = udfora_render::decode_preview_image_rgba(
        include_bytes!("../../../packaging/assets/udfora.png"),
        0,
        1,
        128,
        udfora_render::PreviewEngine::RasterDecode,
        &udfora_core::SecurityLimits::default(),
    )
    .ok()?;
    window::icon::from_rgba(icon.rgba, icon.width, icon.height).ok()
}

/// Arguments are documents to open, so the program can serve as an "open with" target.
fn main() -> iced::Result {
    // Rust invokes this hook even when a worker catches the panic. Its default payload
    // can quote private text, including a complete paragraph on a UTF-8 indexing error.
    std::panic::set_hook(Box::new(|_| {
        let _ = writeln!(
            std::io::stderr().lock(),
            "Udfora · Beklenmeyen hata / Internal error"
        );
    }));
    let files: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    iced::application(
        move || App::new(files.clone(), preferences::Store::for_user()),
        App::update,
        views::view,
    )
    .title(App::title)
    .theme(App::iced_theme)
    .subscription(App::subscription)
    .window(window::Settings {
        size: WINDOW_SIZE,
        icon: app_icon(),
        min_size: Some(MIN_WINDOW_SIZE),
        ..window::Settings::default()
    })
    // The application stops running conversions first and then exits by itself.
    .exit_on_close_request(false)
    .run()
}
