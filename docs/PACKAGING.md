# Packaging

What can be produced today, per platform, with the exact commands.
Nothing here is code-signed.

## Windows - MSI for the `rih` CLI (verified 2026-12-22)

Built with [cargo-wix](https://github.com/volks73/cargo-wix) and the WiX 3.14 toolset.
The installer source is committed at `crates/rih-cli/wix/main.wxs`.

Setup once:

1. `cargo install cargo-wix`
2. Download the WiX 3 binaries (`wix314-binaries.zip` from the wix3 releases)
   and put the folder containing `candle.exe` and `light.exe` on `PATH`
   (or point `RIH_WIX_BIN` at it; `xtask` also reuses Tauri's cached
   `WixTools-3.14.1` when present).

Build with one command:

```powershell
cargo xtask dist
```

That runs `cargo build --release -p rih-cli` and then
`cargo wix -p rih-cli --no-build --target-bin-dir <release dir>`. The manual
equivalent is:

```powershell
cargo wix init -p rih-cli                                    # only if wix/main.wxs is missing
cargo build --release -p rih-cli
cargo wix -p rih-cli --no-build --target-bin-dir <release dir>
```

The `--target-bin-dir` flag is only needed when `CARGO_TARGET_DIR` points
somewhere other than the repository's `target`.

Output: `target\wix\rih-cli-0.1.0.1-x86_64.msi` (about 500 KiB).

The workspace version is a pre-release (`0.1.0-alpha.1`); WiX needs a numeric
version, so cargo-wix maps it to the four-part MSI version `0.1.0.1`.

Verified: `msiexec /a <msi> /qn TARGETDIR=<folder>` extracts the package and
`<folder>\PFiles\rih-cli\bin\rih.exe --version` prints `rih 0.1.0-alpha.1`.

Not done yet: code signing, MSIX, upgrade/downgrade policy, a per-machine vs
per-user decision, and an installer for the music app (it is an example, not a
binary target).

## Linux - AppImage for the `rih` CLI (unsigned, CI-verified)

Script: `tools/packaging/build-linux-appimage.sh`. It builds the release
binary, assembles `target/release/AppDir` (binary, `AppRun`, `.desktop`, icon
from `tools/packaging/rih.png`) and, when `APPIMAGETOOL` or `appimagetool` on
`PATH` is available, packages `target/release/RIH-x86_64.AppImage` and runs it
with `APPIMAGE_EXTRACT_AND_RUN=1 ... --version`.

CI job `linux-appimage` in `.github/workflows/package.yml` (run `52148949207`):

- downloads the continuous `appimagetool` AppImage and extracts it
  (`./appimagetool --appimage-extract`) so no FUSE is needed;
- builds `RIH-x86_64.AppImage` (1,382,904 bytes) with `appimagetool`;
- verifies `APPIMAGE_EXTRACT_AND_RUN=1 RIH-x86_64.AppImage --version` prints
  `rih 0.1.0-alpha.1`;
- uploads the artifact `rih-linux-appimage`.

Not done yet: Flatpak, signing.

## macOS - `.app` + `.dmg` (unsigned, CI job `macos-app`)

Script: `tools/packaging/build-macos-app.sh`. It builds the release binary,
creates `target/release/RIH.app` (`Contents/MacOS/rih`, `Info.plist`,
ad-hoc `codesign --sign -` when available), verifies
`RIH.app/Contents/MacOS/rih --version`, then creates and verifies
`target/release/RIH.dmg` with `hdiutil`.

`.github/workflows/package.yml` runs the script on `macos-latest`, zips the app
(`ditto -c -k --keepParent`) and uploads `rih-macos-app` (`RIH.dmg` +
`RIH.app.zip`). CI run `52148949207` (rerun) job `macos-app` passed:
`RIH.app/Contents/MacOS/rih --version` printed `rih 0.1.0-alpha.1`,
`hdiutil verify` reported the checksum VALID, `RIH.dmg` 647,235 bytes and
`RIH.app.zip` 307,145 bytes were uploaded.

Signing with a Developer ID certificate and notarization still require Apple
credentials and are not done yet.

The same workflow can be triggered manually (`workflow_dispatch`).

## GitHub Release (tag-triggered, unsigned)

Pushing a version tag (for example `v0.1.0-alpha.1`) runs the `release` job in
`.github/workflows/package.yml` after the three package jobs succeed, and
creates a GitHub Release with these assets:

| Asset | Built on | Verified by the job |
| --- | --- | --- |
| `RIH-<tag>-x86_64.msi` | `windows-latest` (`cargo-wix` + WiX 3.14 + `cargo xtask dist`) | MSI exists under `target/wix` (516,096 bytes) |
| `RIH-<tag>-x86_64.AppImage` | `ubuntu-latest` (appimagetool, no FUSE) | `--version` prints `rih 0.1.0-alpha.1` |
| `RIH-<tag>-macos.dmg` + `RIH-<tag>-macos.app.zip` | `macos-latest` (`hdiutil`, ad-hoc codesign) | `hdiutil verify` VALID; `--version` prints `rih 0.1.0-alpha.1` |

Verified run: `52162340713` on tag `v0.1.0-alpha.1` — jobs `linux-appimage`,
`macos-app`, `windows-msi` and `release` all green; release
<https://github.com/geethudinoyt/rih/releases/tag/v0.1.0-alpha.1> carries the
four assets.

Not done: Windows code signing (Authenticode certificate), Apple Developer ID
signing + notarization. Artifacts are unsigned.

## CI status note

GitHub-hosted macOS runners are occasionally unavailable ("The job was not
acquired by Runner of type hosted"); a rerun of the same workflow succeeded.
Re-run the failed jobs before treating a macOS job as a code failure.

Not produced: macOS signed/notarized artifacts, Flatpak, tray/desktop entries
for the GUI examples.
