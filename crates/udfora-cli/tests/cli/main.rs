//! End-to-end tests of the `udfora` program.

mod convert;
#[cfg(target_os = "linux")]
mod desktop;
#[path = "../../../../tests/regression/cli04.rs"]
mod phase04;
mod support;
