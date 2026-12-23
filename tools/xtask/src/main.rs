//! Repository automation: `cargo xtask dist` builds distributable artifacts.
//!
//! The `xtask` alias lives in `.cargo/config.toml`. Nothing in the SDK depends
//! on this crate; it is developer tooling.

use std::env;
use std::path::{Path, PathBuf};
use std::process::{self, Command};

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("dist") => dist(),
        Some("help" | "--help" | "-h") | None => usage(),
        Some(other) => {
            eprintln!("unknown xtask: {other}");
            usage();
            process::exit(2);
        }
    }
}

fn usage() {
    println!("usage: cargo xtask dist");
    println!("  dist   build the release `rih` binary and, on Windows, the MSI installer");
}

fn dist() {
    run("cargo", &["build", "--release", "-p", "rih-cli"], None);
    let target_dir = env::var("CARGO_TARGET_DIR").unwrap_or_else(|_| "target".to_string());
    if cfg!(windows) {
        let bin_dir = format!("{target_dir}\\release");
        let Some(wix) = wix_bin_dir() else {
            eprintln!("WiX 3 (candle.exe, light.exe) was not found on PATH.");
            eprintln!("Install the WiX 3 toolset or set RIH_WIX_BIN to its bin folder.");
            process::exit(1);
        };
        println!("using WiX from {}", wix.display());
        run(
            "cargo",
            &[
                "wix",
                "-p",
                "rih-cli",
                "--no-build",
                "--target-bin-dir",
                &bin_dir,
            ],
            Some(&wix),
        );
        println!("installer written under {target_dir}\\wix");
    } else {
        println!("binary: {target_dir}/release/rih");
        println!("macOS and Linux installers are not configured yet (docs/PACKAGING.md)");
    }
}

/// Finds the WiX 3 binaries: `RIH_WIX_BIN`, then PATH, then a Tauri tools cache.
fn wix_bin_dir() -> Option<PathBuf> {
    fn is_wix3(dir: &Path) -> bool {
        dir.join("candle.exe").is_file() && dir.join("light.exe").is_file()
    }
    if let Some(dir) = env::var_os("RIH_WIX_BIN") {
        let dir = PathBuf::from(dir);
        return is_wix3(&dir).then_some(dir);
    }
    if let Some(path) = env::var_os("PATH") {
        for dir in env::split_paths(&path) {
            if is_wix3(&dir) {
                return Some(dir);
            }
        }
    }
    // Tauri keeps its WiX 3 download here; reuse it instead of a manual install.
    let tauri = PathBuf::from(env::var_os("LOCALAPPDATA")?).join("tauri");
    let mut candidates: Vec<PathBuf> = std::fs::read_dir(tauri)
        .ok()?
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            path.file_name()?
                .to_str()?
                .starts_with("WixTools")
                .then_some(path)
        })
        .collect();
    candidates.sort();
    candidates.into_iter().rev().find(|dir| is_wix3(dir))
}

fn run(program: &str, args: &[&str], path_prepend: Option<&Path>) {
    println!("+ {program} {}", args.join(" "));
    let mut command = Command::new(program);
    command.args(args);
    if let Some(dir) = path_prepend {
        let mut paths = vec![dir.to_path_buf()];
        if let Some(path) = env::var_os("PATH") {
            paths.extend(env::split_paths(&path));
        }
        command.env(
            "PATH",
            env::join_paths(paths).expect("PATH entries are valid"),
        );
    }
    let status = command.status().unwrap_or_else(|error| {
        eprintln!("cannot run {program}: {error}");
        process::exit(1);
    });
    if !status.success() {
        process::exit(status.code().unwrap_or(1));
    }
}
