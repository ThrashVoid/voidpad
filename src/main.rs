#![cfg_attr(windows, windows_subsystem = "windows")]
mod gesture;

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
