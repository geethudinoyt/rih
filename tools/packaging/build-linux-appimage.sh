#!/usr/bin/env bash
set -euo pipefail
# Unsigned Linux AppImage scaffold. Run on Linux with appimagetool installed.
# Usage: ./tools/packaging/build-linux-appimage.sh
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"
cargo build --release -p rih-cli
APPDIR="target/release/AppDir"
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/share/applications"
cp target/release/rih "$APPDIR/usr/bin/rih"
cat > "$APPDIR/AppRun" <<'RUN'
#!/bin/sh
exec "$(dirname "$0")/usr/bin/rih" "$@"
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
echo "AppDir prepared at $APPDIR (unsigned). Run appimagetool to produce AppImage."
