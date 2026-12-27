<p align="center">
  <img src="res/brand.webp" alt="VoidPad" width="640">
</p>

# VoidPad

Your touchpad, as music controls. Hold **Caps Lock** and swipe.

![The VoidPad window: a picture of the touchpad with an action on every side](docs/preview.png)

| While you hold the key | |
| --- | --- |
| Swipe left / right | Previous / next track |
| Swipe up / down | Volume |
| Tap | Play / pause |
| Two-finger tap | Mute |

Every gesture can do something else, or nothing: click it in the window and choose. No precision touchpad? Hold the key and move the mouse, turn the wheel, click or right-click.

It works with any player that responds to the media keys on a keyboard: Spotify, YouTube Music in a browser, Apple Music, VLC, Windows Media Player and so on.

A quick press of Caps Lock on its own is still Caps Lock. You can also hold Right Ctrl, Right Alt, Right Shift, Left Ctrl or Left Alt instead.

## Install

Windows 10 or 11, 64-bit. Get the files from the [releases page](https://github.com/ThrashVoid/voidpad/releases).

- **Installer:** run `VoidPad-Setup-<version>.exe`. It installs just for you (no admin rights) to `%LOCALAPPDATA%\Programs\VoidPad`, adds a Start menu shortcut, and can start VoidPad with Windows. Run a newer one to update; your settings stay.
- **Portable:** unzip `VoidPad-<version>-portable.zip` anywhere and run `VoidPad.exe`.

VoidPad isn't code-signed yet, so Windows SmartScreen may say "Windows protected your PC". Click **More info → Run anyway**.

## Using it

- VoidPad lives next to the clock. Click its icon to open the window; right-click it to turn gestures off or to quit.
- With the window open, hold the key and swipe: the picture shows what your fingers do and what that means. This is the quickest way to find the sensitivity you like.
- After a gesture, a small label shows the volume, or the song that starts to play. You can turn it off.
- The window works with the keyboard, with screen readers, in high contrast and with larger text.
- Settings are saved in `%APPDATA%\VoidPad\settings.ini`.

## How it works

- With a **Windows precision touchpad**, VoidPad reads the fingers directly (Raw Input, HID digitizer page 0x0D), so swipes are measured in millimetres on the pad itself. It follows each finger on its own and leaves out palms and a resting thumb.
- Without one (older drivers, or a mouse), it uses pointer movement, clicks and the wheel while the key is held.
- While the key is held, the pointer, clicks and scrolling don't reach the window below. The pointer can be left free in the settings.
- Volume changes in steps of 1% through the Windows audio API, and with the volume keys where that isn't possible. Everything else is a standard media key.
- The song title comes from Windows' own media controls, the same place the volume flyout gets it from.
- Written in Rust against the Win32 API: one small .exe, no runtime, no CPU use when idle.

## Known limits

- Use **one or two fingers**. Windows keeps three- and four-finger swipes for itself and acts on them even while you hold the key.
- Some apps read the touchpad themselves, and may still scroll with a two-finger swipe.
- Gestures don't work while an app running **as administrator** is in front, because Windows doesn't let normal apps watch the input there. Run VoidPad as administrator too if you need that.
- If the hold key seems stuck, for example after a remote desktop session, press it once more. VoidPad also lets go by itself.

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

`cargo test` runs the unit tests on any OS. On Windows, `cargo test --test windows -- --ignored` also starts the real app and uses it: it holds the key, swipes, clicks, and reads the window like a screen reader. It takes over the mouse and the keyboard for a few seconds.

`cargo run --features devtools -- --snapshot <folder>` draws every state of the window and of the on-screen label as pictures.

GitHub Actions (`.github/workflows/build.yml`) runs the tests, uses the app on a real Windows desktop, and builds the installer and zips on every push. On a version tag such as `v1.0.0` it also sends `VoidPad.exe` and then the installer to SignPath for signing, once the signing secrets are set (see below).

Project layout:

Works on any OS, with unit tests:

- `src/gesture.rs`: recognises swipes and taps
- `src/hold.rs`: what the hold key does, and when it is still an ordinary key
- `src/settings.rs`: the settings and their file format
- `src/view.rs`: the window without Windows: layout, texts, mouse and keyboard
- `src/live.rs`: the live picture of a gesture
- `src/theme.rs`, `src/wordmark.rs`: colours and lettering from the logo

Windows only, in `src/app/`:

- `mod.rs`: start, tray icon, and what happens after a gesture
- `input.rs`: keyboard and mouse hooks on their own thread, media keys
- `ptp.rs`: fingers on a precision touchpad (Raw Input, HID)
- `audio.rs`, `media.rs`: volume, and the song that is playing
- `ui.rs`, `paint.rs`, `gfx.rs`: the settings window, drawn with GDI+
- `a11y.rs`: the window for screen readers (UI Automation)
- `osd.rs`: the on-screen label
- `store.rs`, `system.rs`: settings file, start with Windows, Windows' own settings

The rest:

- `tests/windows.rs`: uses the real app on Windows
- `installer/voidpad.nsi`: NSIS installer script
- `tools/make_icons.py`, `tools/make_installer_art.py`: draw the icons and the installer's picture from the logo
- `.github/workflows/build.yml`: CI build and SignPath signing
- `.signpath/artifact-configurations/default.xml`: what SignPath is allowed to sign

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

VoidPad has no network code at all. It watches the keyboard for the key you chose, and uses touchpad and mouse input only while you hold that key. It sends media keys to Windows, changes the volume, and shows the title of the song that Windows says is playing. It keeps nothing but its settings, in `%APPDATA%\VoidPad\settings.ini`.

## License

MIT. See [LICENSE](LICENSE).
