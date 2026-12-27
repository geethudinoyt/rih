#!/usr/bin/env bash
set -euo pipefail
# Unsigned Linux AppImage build. Run on Linux with Rust installed.
# Usage: ./tools/packaging/build-linux-appimage.sh
# Optional: set APPIMAGETOOL to an appimagetool binary (or extracted AppRun).
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"
cargo build --release -p rih-cli
APPDIR="target/release/AppDir"
rm -rf "$APPDIR"
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/share/applications" \
  "$APPDIR/usr/share/icons/hicolor/256x256/apps"
cp target/release/rih "$APPDIR/usr/bin/rih"
cp tools/packaging/rih.png "$APPDIR/usr/share/icons/hicolor/256x256/apps/rih.png"
cp tools/packaging/rih.png "$APPDIR/rih.png"
cat > "$APPDIR/AppRun" <<'RUN'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/rih" "$@"
RUN
chmod +x "$APPDIR/AppRun"
cat > "$APPDIR/usr/share/applications/rih.desktop" <<'DESK'
[Desktop Entry]
Type=Application
Name=RIH
Exec=rih
Icon=rih
Categories=Development;
DESK
cp "$APPDIR/usr/share/applications/rih.desktop" "$APPDIR/rih.desktop"

TOOL="${APPIMAGETOOL:-}"
if [ -z "$TOOL" ] && command -v appimagetool >/dev/null 2>&1; then
  TOOL="$(command -v appimagetool)"
fi
if [ -z "$TOOL" ]; then
  echo "AppDir prepared at $APPDIR (no APPIMAGETOOL / appimagetool on PATH; AppImage not produced)."
  exit 0
fi
OUT="target/release/RIH-x86_64.AppImage"
rm -f "$OUT"
# appimagetool needs an explicit ARCH when run outside a terminal it recognizes.
ARCH=x86_64 "$TOOL" --no-appstream "$APPDIR" "$OUT"
ls -l "$OUT"
APPIMAGE_EXTRACT_AND_RUN=1 "$OUT" --version
