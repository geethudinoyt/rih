#!/usr/bin/env bash
set -euo pipefail
# Unsigned macOS .app bundle scaffold. Run on macOS with Rust installed.
# Usage: ./tools/packaging/build-macos-app.sh
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"
cargo build --release -p rih-cli
APP="target/release/RIH.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/rih "$APP/Contents/MacOS/rih"
cat > "$APP/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>RIH</string>
  <key>CFBundleExecutable</key><string>rih</string>
  <key>CFBundleIdentifier</key><string>dev.rih.cli</string>
  <key>CFBundleVersion</key><string>0.1.0-alpha.1</string>
  <key>CFBundlePackageType</key><string>APPL</string>
</dict></plist>
PLIST
echo "Created $APP (unsigned)"
