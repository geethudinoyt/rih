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

## Signing hooks (CI, optional)

`.github/workflows/package.yml` has optional signing/notarization steps gated on
repository secrets. **Current state: no certificates are configured, so all of
these secrets are unset, the signing steps are skipped, and artifacts remain
unsigned exactly as described above.** These hooks are **untested paths**: no
Windows or Apple certificates were available, so the steps have never been
exercised in CI. Treat them as wiring, not verified releases.

The secret values are mapped to job-level `env` variables and the steps use
`if: ${{ env.<NAME> != '' }}`, because GitHub does not allow the `secrets`
context directly in a step-level `if`.

| Secret | Used by | What it does |
| --- | --- | --- |
| `WINDOWS_CERT_PFX_BASE64` | `windows-msi` → **Sign MSI and rih.exe (optional)** | Base64 of an Authenticode `.pfx` (code-signing cert + private key). When non-empty, the step decodes it to a file under `$RUNNER_TEMP`, finds `signtool.exe` under `Windows Kits\10\bin` (x64), and signs `target/wix/*.msi` and `target/release/rih.exe` (if present) with `signtool sign /fd SHA256 /tr http://timestamp.digicert.com /td SHA256`. The temp `.pfx` is deleted in a `finally` block. Runs before **Upload MSI**, so the uploaded MSI is signed. |
| `WINDOWS_CERT_PFX_PASSWORD` | `windows-msi` | Password for the `.pfx` (passed to `signtool /p`; omitted if empty). |
| `MACOS_CERT_P12_BASE64` | `macos-app` → **Sign .app and rebuild .dmg (optional)** | Base64 of a Developer ID Application `.p12` (cert + private key). When non-empty, the step decodes it to `$RUNNER_TEMP/cert.p12`, creates a temporary keychain in `$RUNNER_TEMP`, imports the cert, lists identities for debugging, picks the first `Developer ID Application` identity, and runs `codesign --force --deep --options runtime --timestamp --sign <identity> target/release/RIH.app`. It then re-zips `RIH.app.zip` and rebuilds `target/release/RIH.dmg` over the signed app with `hdiutil create ... -ov` and verifies it with `hdiutil verify`. The cert file and temporary keychain are deleted on exit. Runs before **Upload macOS artifacts**. |
| `MACOS_CERT_PASSWORD` | `macos-app` | Password for the `.p12` (used on `security import -P`). |
| `MACOS_KEYCHAIN_PASSWORD` | `macos-app` | Arbitrary password for the temporary keychain created during the job. |
| `APPLE_ID` | `macos-app` → **Notarize and staple .dmg (optional)** | Apple ID for `xcrun notarytool submit`. |
| `APPLE_TEAM_ID` | `macos-app` | Apple Developer team ID for `notarytool submit --team-id`. |
| `APPLE_APP_PASSWORD` | `macos-app` | App-specific password for the Apple ID (`notarytool submit --password`). |

The notarization step runs only when the macOS cert secret **and** all three
Apple credential secrets are set. It submits `target/release/RIH.dmg` with
`xcrun notarytool submit ... --wait`, then runs `xcrun stapler staple` and
`xcrun stapler validate` on the `.dmg`.

Creating the base64 values:

```powershell
# Windows
[Convert]::ToBase64String([IO.File]::ReadAllBytes('cert.pfx'))
```

```bash
# macOS
base64 -i cert.p12 | tr -d '\n'
```

Caveats while the hooks are untested:

- Secrets are exposed only to `windows-msi` / `macos-app` job env; the unsigned
  path (secrets unset) still builds and uploads ad-hoc signed macOS artifacts
  and an unsigned MSI/AppImage as before.
- Only the `.dmg` is submitted for notarization and stapled; the `.app.zip` is
  rebuilt from the signed `.app` but is not itself stapled (Gatekeeper checks
  the online ticket for zipped apps).
- The `release` job's notes still say "Unsigned artifacts"; asset collection is
  unchanged and picks up the signed/notarized files from the same artifact
  paths.
- If the secrets are only partially set (for example Apple credentials without
  `MACOS_CERT_P12_BASE64`), the signing/notarization steps are skipped.

## CI status note

GitHub-hosted macOS runners are occasionally unavailable ("The job was not
acquired by Runner of type hosted"); a rerun of the same workflow succeeded.
Re-run the failed jobs before treating a macOS job as a code failure.

Not produced: macOS signed/notarized artifacts, Flatpak, tray/desktop entries
for the GUI examples.
