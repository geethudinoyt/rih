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

## macOS and Linux

Not produced yet: a macOS `.app` + `.dmg` and a Linux AppImage or Flatpak are
still open in `docs/BACKLOG.md` (M2 2f). `cargo xtask dist` builds the release
binary there and prints that installers are not configured; on Windows it also
builds the MSI above.
