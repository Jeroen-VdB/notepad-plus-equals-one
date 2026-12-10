#!/bin/sh
# Builds the release executable and assembles a runnable folder in rust/dist.
#
#   ./package.sh [target]        (default target: x86_64-pc-windows-gnu)
#
# The folder layout is the one the original program uses, so existing
# plugins can be copied into dist/plugins/<Name>/<Name>.dll unchanged.
set -eu

TARGET="${1:-x86_64-pc-windows-gnu}"
HERE="$(cd "$(dirname "$0")" && pwd)"
SRC="$HERE/../PowerEditor"
DIST="$HERE/dist"

(cd "$HERE" && cargo build --release --target "$TARGET")

rm -rf "$DIST"
mkdir -p "$DIST/plugins" "$DIST/themes"
cp "$HERE/target/$TARGET/release/notepadpp.exe" "$DIST/notepad++.exe"
cp "$SRC/src/langs.model.xml" "$SRC/src/stylers.model.xml" "$DIST/"
cp "$SRC/installer/themes/"*.xml "$DIST/themes/"
cp "$HERE/../LICENSE" "$DIST/"

echo "Packaged $DIST"
