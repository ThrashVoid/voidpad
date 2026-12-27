#!/usr/bin/env bash
# Builds VoidPad for Windows (cross-compiled with mingw-w64) and packages it into dist/.
#
#   tools/package.sh            build everything (exe, installer, zips)
#   tools/package.sh exe        build VoidPad.exe into dist/stage/
#   tools/package.sh installer  build the installer from whatever VoidPad.exe is in dist/stage/
#   tools/package.sh zips       build the portable and source zips
#
# The CI workflow runs these steps one at a time so each .exe can be signed in between.
set -euo pipefail
cd "$(dirname "$0")/.."
VER=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)

exe() {
  cargo build --release --target x86_64-pc-windows-gnu
  rm -rf dist && mkdir -p dist/stage
  cp target/x86_64-pc-windows-gnu/release/voidpad.exe dist/stage/VoidPad.exe
  tools/check_exe.py dist/stage/VoidPad.exe
  cp installer/README.txt dist/stage/README.txt
}
installer() {
  (cd installer && makensis -V2 -DVERSION="$VER" voidpad.nsi)
}
zips() {
  rm -f dist/VoidPad-"$VER"-portable.zip dist/VoidPad-"$VER"-source.zip
  (cd dist/stage && zip -q -9 ../VoidPad-"$VER"-portable.zip VoidPad.exe README.txt)
  zip -q -9 -r dist/VoidPad-"$VER"-source.zip LICENSE Cargo.toml Cargo.lock rust-toolchain.toml build.rs README.md docs \
    src tests crates res installer tools .github .signpath
}

case "${1:-all}" in
  exe) exe ;;
  installer) installer ;;
  zips) zips ;;
  all) exe; installer; zips ;;
  *) echo "usage: $0 [exe|installer|zips|all]" >&2; exit 2 ;;
esac
ls -la dist
