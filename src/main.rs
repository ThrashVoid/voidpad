#![cfg_attr(windows, windows_subsystem = "windows")]
// Elsewhere only the tests use most of the code.
#![cfg_attr(not(windows), allow(dead_code))]
mod live;
mod theme;
mod view;
mod wordmark;

use voidpad_core::{gesture, settings};

#[cfg(windows)]
mod app;

#[cfg(windows)]
fn main() {
    app::run();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("VoidPad is a Windows app. On this OS only `cargo test` is useful.");
}
