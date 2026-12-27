#![cfg_attr(windows, windows_subsystem = "windows")]
// Elsewhere only the tests use most of the code.
#![cfg_attr(not(windows), allow(dead_code))]
mod gesture;
mod hold;
mod live;
mod settings;
mod theme;
mod view;
mod wordmark;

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
