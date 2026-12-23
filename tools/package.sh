#!/usr/bin/env bash
# Builds VoidPad for Windows and packages the installer, portable zip and source zip into dist/.
set -euo pipefail
cd "$(dirname "$0")/.."
VER=1.0.0
cargo build --release --target x86_64-pc-windows-gnu
rm -rf dist && mkdir -p dist/stage
cp target/x86_64-pc-windows-gnu/release/voidpad.exe dist/stage/VoidPad.exe
cat > dist/stage/README.txt <<'TXT'
VoidPad 1.0.0 - your touchpad as music controls

Hold Caps Lock (or the key you pick in settings), then:
  Swipe left / right   previous / next track
  Tap or click         play / pause
  Swipe up / down      volume

A quick tap of Caps Lock on its own still works as Caps Lock.
Use one or two fingers; three- and four-finger swipes belong to Windows.
Click the tray icon to open settings. Right-click it to pause or quit.
Settings are saved in %APPDATA%\VoidPad\settings.ini.
TXT
(cd installer && makensis -V2 voidpad.nsi)
(cd dist/stage && zip -q -9 ../VoidPad-$VER-portable.zip VoidPad.exe README.txt)
git ls-files >/dev/null 2>&1 || true
zip -q -9 -r dist/VoidPad-$VER-source.zip LICENSE Cargo.toml Cargo.lock build.rs README.md src res installer tools
ls -la dist
