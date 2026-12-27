# VoidPad

![VoidPad settings](docs/preview.png)

Your touchpad, as music controls. Hold a key, then:

| Gesture (while holding the key) | Action |
| --- | --- |
| Swipe left / right | Previous / next track |
| Swipe up / down | Volume up / down, 1% at a time |
| Tap or click | Play / pause |
| Two-finger tap or right-click | Mute |

Every gesture can be given another action, or none.

It works with any player that responds to the keyboard media keys: Spotify, YouTube Music in a browser, Apple Music, VLC, Windows Media Player and so on.

The default hold key is **Caps Lock**. A quick tap of Caps Lock on its own still toggles Caps Lock as normal; it's only held-and-swiped that becomes a gesture. You can pick Right Ctrl, Right Alt, Right Shift, Left Ctrl or Left Alt instead.

## Install

- **Installer:** download `VoidPad-Setup-<version>.exe` from [Releases](https://github.com/ThrashVoid/voidpad/releases) and run it. It installs just for you (no admin rights) to `%LOCALAPPDATA%\Programs\VoidPad`, adds a Start menu shortcut, and can start VoidPad with Windows.
- **Portable:** unzip `VoidPad-<version>-portable.zip` anywhere and run `VoidPad.exe`.

No release is out yet. Until then, build it from source (see below).

VoidPad isn't code-signed, so Windows SmartScreen may say "Windows protected your PC". Click **More info → Run anyway**.

## Using it

- VoidPad lives in the system tray. Click the tray icon to open settings; right-click to turn gestures off or to quit.
- Settings: hold key, the action of each gesture, sensitivity, reverse swipe direction, freeze the pointer while holding, on-screen feedback, start with Windows.
- Settings are saved in `%APPDATA%\VoidPad\settings.ini`.

## How it works

- With a **Windows Precision Touchpad**, VoidPad reads finger positions directly through Raw Input (HID digitizer page 0x0D), so swipes are measured on the pad itself.
- Without one (older Synaptics/Elan drivers, or a mouse), it falls back to pointer movement, clicks and the scroll wheel while the key is held.
- While the key is held, the pointer, clicks and scrolling are held back so nothing underneath gets clicked or scrolled.
- It sends the standard media keys (`VK_MEDIA_PREV_TRACK`, `VK_MEDIA_PLAY_PAUSE`, `VK_MEDIA_NEXT_TRACK`) and changes the volume of the default speaker directly, or with the volume keys if that fails.
- Written in Rust against the Win32 API directly: a single ~600 KB .exe, no runtime, near-zero CPU when idle.

## Known limits

- Use **one or two fingers**. Three- and four-finger swipes are reserved by Windows and never reach apps.
- Gestures don't work while an app running **as administrator** is focused (Windows blocks normal apps from watching input there), unless VoidPad is also run as administrator.
- If Caps Lock somehow stays "held" (for example after a remote desktop session), VoidPad lets go about 1.5 seconds after the key stops repeating.

## Building from source

Requires Rust 1.88+.

```
# On Windows
cargo build --release

# Cross-compiling from Linux
rustup target add x86_64-pc-windows-gnu
sudo apt install mingw-w64 nsis
cargo build --release --target x86_64-pc-windows-gnu
./tools/package.sh          # builds the installer and zips into dist/
```

`cargo test --workspace` runs the unit tests on any OS. `cargo test --test windows -- --ignored` uses the real app on Windows, and takes over the mouse and keyboard while it runs.

GitHub Actions (`.github/workflows/build.yml`) runs the tests and builds the installer and zips on every push. On a version tag such as `v1.1.0` it also sends `VoidPad.exe` and then the installer to SignPath for signing, once the signing secrets are set (see below).

Project layout:

- `crates/voidpad-core`: everything except the window, as a library that other programs can build in
  - `src/gesture.rs`, `src/hold.rs`, `src/settings.rs`: gestures, the hold key and the settings; platform independent, with unit tests
  - `src/win/input.rs`, `src/win/ptp.rs`: keyboard and mouse hooks, Precision Touchpad Raw Input / HID parsing
  - `src/win/audio.rs`, `src/win/media.rs`: volume and the title of the song (Cargo feature `media`)
  - `src/win/turn.rs`: makes sure only one program at a time reacts to gestures
- `src/app/mod.rs`: tray app
- `src/view.rs`, `src/live.rs`, `src/theme.rs`: what the settings window shows; platform independent, with unit tests
- `src/app/ui.rs`, `src/app/paint.rs`, `src/app/gfx.rs`: the settings window (custom drawn with GDI+)
- `src/app/a11y.rs`: screen readers
- `src/app/osd.rs`: on-screen feedback pill
- `src/app/store.rs`: settings file and start-with-Windows
- `tests/windows.rs`: uses the real app on Windows
- `installer/voidpad.nsi`: NSIS installer script
- `tools/make_icons.py`: regenerates the icons
- `.github/workflows/build.yml`: CI build and SignPath signing
- `.signpath/artifact-configurations/default.xml`: what SignPath is allowed to sign

## VoidPad inside another program

`voidpad-core` lets another Windows program offer the same gestures. The start of [`crates/voidpad-core/src/lib.rs`](crates/voidpad-core/src/lib.rs) shows how.

If VoidPad runs at the same time, the other program steps aside, and carries on when VoidPad closes. A gesture never counts twice.

## Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

Team roles and their members:

- Authors (committers): [Shaik Hanif (@ThrashVoid)](https://github.com/ThrashVoid)
- Reviewers: [Shaik Hanif (@ThrashVoid)](https://github.com/ThrashVoid)
- Approvers: [Shaik Hanif (@ThrashVoid)](https://github.com/ThrashVoid)

Every signed file is built from this repository's source by GitHub Actions, and each release is approved by hand before it is signed. Only `VoidPad.exe` and the VoidPad installer are signed, and both carry VoidPad's product name and version.

Signed releases start once SignPath Foundation has accepted the project. Until then, builds are unsigned.

### Privacy policy

This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.

VoidPad has no network code at all. It reads touchpad, keyboard and mouse input on your PC only while you hold the chosen key, sends media keys to Windows, and saves its settings to `%APPDATA%\VoidPad\settings.ini`.

## License

MIT. See [LICENSE](LICENSE).
