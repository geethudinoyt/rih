use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, SystemTime};

mod snapshot;

#[cfg(windows)]
use std::os::windows::io::AsRawHandle;
#[cfg(windows)]
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
#[cfg(windows)]
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
#[cfg(windows)]
use windows_sys::Win32::System::Threading::{WaitForSingleObject, INFINITE};

const TOP_USAGE: &str = concat!(
    "Usage:\n  rih new <name> [--dir <parent>]\n  rih run [--release] [--path <dir>]\n",
    "  rih run --watch [--release] [--path <dir>]\n  rih doctor\n",
    "  rih render --snapshot <file.png>\n  rih --help\n  rih --version"
);
const NEW_USAGE: &str = concat!(
    "Usage: rih new <name> [--dir <parent>]\n\n",
    "Creates a starter desktop application.\n",
    "  <name>          project name and destination folder name\n",
    "  --dir <parent>  parent directory to create the project in (default: cwd)"
);
const RUN_USAGE: &str = concat!(
    "Usage: rih run [--release] [--path <dir>] [--watch]\n\n",
    "Runs the project's binary with cargo. Watch mode restarts on source or manifest changes."
);
const DOCTOR_USAGE: &str = "Usage: rih doctor";
const RENDER_USAGE: &str = "Usage: rih render --snapshot <file.png>";
static INTERRUPTED: AtomicBool = AtomicBool::new(false);
const CARGO_TEMPLATE: &str = include_str!("../templates/Cargo.toml.tmpl");
const MAIN_TEMPLATE: &str = include_str!("../templates/main.rs");
const GITIGNORE_TEMPLATE: &str = include_str!("../templates/.gitignore.tmpl");
const README_TEMPLATE: &str = include_str!("../templates/README.md");
/// Version of the published `rih` / `rih-desktop` crates that an installed
/// `rih-cli` (for example `cargo install rih-cli`) scaffolds against when the
/// RIH workspace is not sitting beside the binary.
const PUBLISHED_RIH_VERSION: &str = "0.1.0-alpha.1";
const KEYWORDS: &[&str] = &[
    "as", "async", "await", "become", "box", "break", "const", "continue", "crate", "do", "dyn",
    "else", "enum", "extern", "false", "final", "fn", "for", "if", "impl", "in", "let", "loop",
    "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "ref", "return", "self",
    "Self", "static", "struct", "super", "trait", "true", "try", "type", "typeof", "unsafe",
    "unsized", "use", "virtual", "where", "while", "yield",
];

fn main() {
    match execute(env::args_os().skip(1).collect()) {
        Ok(code) => std::process::exit(code),
        Err(message) => {
            eprintln!("rih: {message}");
            std::process::exit(1);
        }
    }
}

fn execute(args: Vec<OsString>) -> Result<i32, String> {
    let Some(command) = args.first() else {
        println!("{TOP_USAGE}");
        return Ok(0);
    };
    if command.as_os_str() == OsStr::new("--help") || command.as_os_str() == OsStr::new("-h") {
        println!("{TOP_USAGE}");
        return Ok(0);
    }
    if command.as_os_str() == OsStr::new("--version") || command.as_os_str() == OsStr::new("-V") {
        println!("rih {}", env!("CARGO_PKG_VERSION"));
        return Ok(0);
    }
    if command.as_os_str() == OsStr::new("new") {
        run_new(&args[1..])?;
        return Ok(0);
    }
    if command.as_os_str() == OsStr::new("run") {
        let options = parse_run_args(&args[1..])?;
        if options.help {
            println!("{RUN_USAGE}");
            return Ok(0);
        }
        return run_project(&options, OsStr::new("cargo"));
    }
    if command.as_os_str() == OsStr::new("doctor") {
        return run_doctor(&args[1..]);
    }
    if command.as_os_str() == OsStr::new("render") {
        return run_render(&args[1..]);
    }
    Err(format!(
        "unknown command `{}`\n{TOP_USAGE}",
        command.to_string_lossy()
    ))
}

fn run_render(args: &[OsString]) -> Result<i32, String> {
    if args.len() == 1
        && (args[0].as_os_str() == OsStr::new("--help") || args[0].as_os_str() == OsStr::new("-h"))
    {
        println!("{RENDER_USAGE}");
        return Ok(0);
    }
    if args.len() != 2 || args[0].as_os_str() != OsStr::new("--snapshot") {
        return Err(format!("expected `--snapshot <file.png>`\n{RENDER_USAGE}"));
    }
    let path = PathBuf::from(&args[1]);
    if !path
        .extension()
        .and_then(OsStr::to_str)
        .is_some_and(|extension| extension.eq_ignore_ascii_case("png"))
    {
        return Err("snapshot path must end in `.png`".to_string());
    }
    fs::write(&path, snapshot::render_demo_png())
        .map_err(|error| format!("cannot write snapshot {}: {error}", path.display()))?;
    println!("Rendered demo snapshot to {}", path.display());
    Ok(0)
}

#[derive(Debug, Default, PartialEq, Eq)]
struct RunOptions {
    release: bool,
    path: Option<PathBuf>,
    watch: bool,
    help: bool,
}

fn parse_run_args(args: &[OsString]) -> Result<RunOptions, String> {
    let mut options = RunOptions::default();
    let mut index = 0;
    while index < args.len() {
        match args[index].to_str() {
            Some("--help") | Some("-h") => options.help = true,
            Some("--release") => {
                if options.release {
                    return Err("`--release` may only be supplied once".to_string());
                }
                options.release = true;
            }
            Some("--watch") => {
                if options.watch {
                    return Err("`--watch` may only be supplied once".to_string());
                }
                options.watch = true;
            }
            Some("--path") => {
                if options.path.is_some() {
                    return Err("`--path` may only be supplied once".to_string());
                }
                index += 1;
                let Some(path) = args.get(index) else {
                    return Err("`--path` requires a directory".to_string());
                };
                if path.to_string_lossy().starts_with('-') {
                    return Err("`--path` requires a directory".to_string());
                }
                options.path = Some(PathBuf::from(path));
            }
            Some(unknown) => return Err(format!("unknown run option `{unknown}`\n{RUN_USAGE}")),
            None => return Err("run arguments must be valid UTF-8".to_string()),
        }
        index += 1;
    }
    if options.help && args.len() != 1 {
        return Err("`--help` must be used by itself".to_string());
    }
    Ok(options)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DoctorPlatform {
    Windows,
    Linux,
    MacOs,
    /// Fallback for targets without a dedicated branch.
    Other,
}

#[derive(Debug, Default)]
struct DoctorSnapshot {
    cargo_version: Option<String>,
    rustc_version: Option<String>,
    rustup_targets: Option<Vec<String>>,
    linker: Option<String>,
    system_font_count: Option<usize>,
}

fn run_doctor(args: &[OsString]) -> Result<i32, String> {
    if args.len() == 1
        && (args[0].as_os_str() == OsStr::new("--help") || args[0].as_os_str() == OsStr::new("-h"))
    {
        println!("{DOCTOR_USAGE}");
        return Ok(0);
    }
    if !args.is_empty() {
        return Err(format!("unexpected doctor argument\n{DOCTOR_USAGE}"));
    }
    let (snapshot, rustup_available) = collect_doctor_snapshot();
    let (report, ready) =
        format_doctor_report(&snapshot, current_doctor_platform(), rustup_available);
    print!("{report}");
    Ok(if ready { 0 } else { 1 })
}

fn collect_doctor_snapshot() -> (DoctorSnapshot, bool) {
    let cargo_version = command_version(OsStr::new("cargo"));
    let rustc_version = command_version(OsStr::new("rustc"));
    let rustup_available = command_version(OsStr::new("rustup")).is_some();
    let rustup_output = capture(OsStr::new("rustup"), &["target", "list", "--installed"]);
    let rustup_targets = rustup_output
        .filter(|output| output.status.success())
        .map(|output| {
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .map(str::trim)
                .filter(|target| !target.is_empty())
                .map(str::to_owned)
                .collect()
        });
    let linker = detect_linker().or_else(verify_by_building);
    #[cfg(feature = "cosmic-text")]
    let system_font_count = rih_text::CosmicTextShaper::new().system_font_count().ok();
    #[cfg(not(feature = "cosmic-text"))]
    let system_font_count = None;
    (
        DoctorSnapshot {
            cargo_version,
            rustc_version,
            rustup_targets,
            linker,
            system_font_count,
        },
        rustup_available,
    )
}

fn command_version(program: &OsStr) -> Option<String> {
    let output = capture(program, &["--version"])?;
    if !output.status.success() {
        return None;
    }
    first_line(&output_text(&output))
}

fn capture(program: &OsStr, args: &[&str]) -> Option<Output> {
    Command::new(program).args(args).output().ok()
}

fn output_text(output: &Output) -> String {
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    text
}

fn first_line(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_owned)
}

fn detect_linker() -> Option<String> {
    #[cfg(windows)]
    if let Some(output) = capture(OsStr::new("link.exe"), &["/?"]) {
        let text = output_text(&output);
        let lower = text.to_ascii_lowercase();
        if lower.contains("microsoft") && lower.contains("linker") {
            return Some(format!(
                "MSVC link.exe ({})",
                first_line(&text).unwrap_or_else(|| "version unavailable".to_string())
            ));
        }
    }
    if let Some(toolchain) = detect_gnu_toolchain() {
        return Some(toolchain);
    }
    #[cfg(target_os = "macos")]
    if let Some(output) = capture(OsStr::new("ld"), &["-v"]) {
        let text = output_text(&output);
        let lower = text.to_ascii_lowercase();
        if output.status.success() && (lower.contains("apple") || lower.contains("ld64")) {
            return Some(format!(
                "Apple linker ({})",
                first_line(&text).unwrap_or_else(|| "version unavailable".to_string())
            ));
        }
    }
    None
}

/// Ground truth for "can this machine link a Rust binary?".
///
/// Scanning `PATH` for `link.exe` or `ld` gives false negatives: MSVC's linker
/// lives inside Visual Studio and is found by cargo through vswhere, not through
/// `PATH`. A one-file, dependency-free `cargo build` answers the real question,
/// so detection only has to *name* the toolchain, not prove it.
fn verify_by_building() -> Option<String> {
    let root = std::env::temp_dir().join("rih-doctor-link-probe");
    let _ = fs::remove_dir_all(&root);
    let source = root.join("src");
    if fs::create_dir_all(&source).is_err() {
        return None;
    }
    let manifest = "[package]\nname = \"rih_doctor_probe\"\nversion = \"0.0.0\"\n\
                    edition = \"2021\"\n\n[workspace]\n";
    if fs::write(root.join("Cargo.toml"), manifest).is_err() {
        return None;
    }
    if fs::write(source.join("main.rs"), "fn main() {}\n").is_err() {
        return None;
    }
    let status = std::process::Command::new("cargo")
        .current_dir(&root)
        .args(["build", "--quiet"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    let _ = fs::remove_dir_all(&root);
    match status {
        Ok(status) if status.success() => Some("verified by building a test binary".to_string()),
        _ => None,
    }
}

fn detect_gnu_toolchain() -> Option<String> {
    let linker_text = [
        "ld",
        "ld.exe",
        "gld",
        "gld.exe",
        "x86_64-w64-mingw32-ld.exe",
    ]
    .iter()
    .find_map(|name| {
        let output = capture(OsStr::new(name), &["--version"])?;
        if !output.status.success() {
            return None;
        }
        let text = output_text(&output);
        text.to_ascii_lowercase().contains("gnu ld").then_some(text)
    })?;
    let compiler = [
        "gcc",
        "gcc.exe",
        "gcc-15",
        "gcc-14",
        "gcc-13",
        "x86_64-w64-mingw32-gcc",
        "x86_64-w64-mingw32-gcc.exe",
    ]
    .iter()
    .find_map(|name| command_version(OsStr::new(name)))?;
    Some(format!(
        "GNU toolchain ({}; {})",
        compiler,
        first_line(&linker_text).unwrap_or_else(|| "GNU ld".to_string())
    ))
}

fn format_doctor_report(
    snapshot: &DoctorSnapshot,
    platform: DoctorPlatform,
    rustup_available: bool,
) -> (String, bool) {
    let mut report = String::new();
    let mut ready = true;
    append_probe(
        &mut report,
        "cargo",
        snapshot.cargo_version.as_deref(),
        component_fix("cargo", platform, rustup_available),
        &mut ready,
    );
    append_probe(
        &mut report,
        "rustc",
        snapshot.rustc_version.as_deref(),
        component_fix("rustc", platform, rustup_available),
        &mut ready,
    );
    match &snapshot.rustup_targets {
        Some(targets) => {
            let installed = if targets.is_empty() {
                "(none installed)".to_string()
            } else {
                targets.join(", ")
            };
            report.push_str(&format!("rustup targets: {installed}\n"));
        }
        None => {
            ready = false;
            report.push_str("rustup targets: unavailable\n");
            let fix = if rustup_available {
                "rustup default stable"
            } else {
                rustup_install_fix(platform)
            };
            report.push_str(&format!("  Fix: {fix}\n"));
        }
    }
    append_probe(
        &mut report,
        "linker",
        snapshot.linker.as_deref(),
        linker_fix(platform),
        &mut ready,
    );
    match snapshot.system_font_count {
        Some(count) => report.push_str(&format!(
            "system fonts: {} ({count} found)\n",
            if count == 0 { "not found" } else { "found" }
        )),
        None => report.push_str("system fonts: unavailable (system shaper disabled)\n"),
    }
    let wasm_installed = snapshot.rustup_targets.as_ref().is_some_and(|targets| {
        targets
            .iter()
            .any(|target| target == "wasm32-unknown-unknown")
    });
    if wasm_installed {
        report.push_str("wasm32-unknown-unknown: installed\n");
    } else {
        ready = false;
        report.push_str("wasm32-unknown-unknown: missing\n");
        report.push_str("  Fix: rustup target add wasm32-unknown-unknown\n");
    }
    report.push_str(if ready {
        "Doctor: ready\n"
    } else {
        "Doctor: missing requirements\n"
    });
    (report, ready)
}

fn append_probe(
    report: &mut String,
    name: &str,
    value: Option<&str>,
    fix: String,
    ready: &mut bool,
) {
    if let Some(value) = value {
        report.push_str(&format!("{name}: {value}\n"));
    } else {
        *ready = false;
        report.push_str(&format!("{name}: missing\n  Fix: {fix}\n"));
    }
}

fn component_fix(component: &str, platform: DoctorPlatform, rustup_available: bool) -> String {
    if rustup_available {
        format!("rustup toolchain install stable --component {component}")
    } else {
        rustup_install_fix(platform).to_string()
    }
}

fn rustup_install_fix(platform: DoctorPlatform) -> &'static str {
    match platform {
        DoctorPlatform::Windows => "winget install --id Rustlang.Rustup --exact",
        _ => "curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh",
    }
}

fn linker_fix(platform: DoctorPlatform) -> String {
    match platform {
        DoctorPlatform::Windows => concat!(
            "winget install --id Microsoft.VisualStudio.2022.BuildTools --exact --override ",
            "\"--wait --passive --add Microsoft.VisualStudio.Workload.VCTools ",
            "--includeRecommended\""
        )
        .to_string(),
        DoctorPlatform::MacOs => "brew install gcc binutils".to_string(),
        DoctorPlatform::Linux | DoctorPlatform::Other => {
            "sudo apt-get update && sudo apt-get install --yes build-essential".to_string()
        }
    }
}

fn current_doctor_platform() -> DoctorPlatform {
    // `cfg!` rather than `#[cfg]` so every variant is named in code that compiles
    // on every target; the compiler folds the branches away, and dead-code
    // analysis stops reporting the variants of the other platforms.
    if cfg!(windows) {
        DoctorPlatform::Windows
    } else if cfg!(target_os = "linux") {
        DoctorPlatform::Linux
    } else if cfg!(target_os = "macos") {
        DoctorPlatform::MacOs
    } else {
        DoctorPlatform::Other
    }
}

fn resolve_project_root(path: Option<&Path>, cwd: &Path) -> Result<PathBuf, String> {
    let requested = path.unwrap_or(cwd);
    let root = if requested.is_absolute() {
        requested.to_path_buf()
    } else {
        cwd.join(requested)
    };
    let root = root.canonicalize().map_err(|error| {
        format!(
            "cannot resolve project directory {}: {error}",
            root.display()
        )
    })?;
    if !root.is_dir() {
        return Err(format!(
            "project path is not a directory: {}",
            root.display()
        ));
    }
    if !root.join("Cargo.toml").is_file() {
        return Err(format!("no Cargo.toml found in {}", root.display()));
    }
    Ok(root)
}

fn run_project(options: &RunOptions, cargo: &OsStr) -> Result<i32, String> {
    INTERRUPTED.store(false, Ordering::SeqCst);
    install_interrupt_handler()?;
    let cwd =
        env::current_dir().map_err(|error| format!("cannot read current directory: {error}"))?;
    let project = resolve_project_root(options.path.as_deref(), &cwd)?;
    if options.watch {
        run_watch(&project, options.release, cargo)
    } else {
        let mut child = spawn_cargo(&project, options.release, cargo)?;
        let status = wait_or_interrupt(&mut child)?;
        Ok(status.map(|status| status.code().unwrap_or(1)).unwrap_or(0))
    }
}

fn spawn_cargo(project: &Path, release: bool, cargo: &OsStr) -> Result<ChildGuard, String> {
    let mut command = Command::new(cargo);
    command
        .arg("run")
        .current_dir(project)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
    if release {
        command.arg("--release");
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    // `child` is only mutated on Windows (job-object error/cleanup paths).
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut child = command
        .spawn()
        .map_err(|error| format!("cannot start cargo: {error}"))?;
    #[cfg(unix)]
    let process_group = child.id() as i32;
    #[cfg(windows)]
    let job = match JobObject::assign(&child) {
        Ok(job) => job,
        Err(error) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
    };
    Ok(ChildGuard {
        child: Some(child),
        #[cfg(unix)]
        process_group,
        #[cfg(windows)]
        job: Some(job),
    })
}

struct ChildGuard {
    child: Option<Child>,
    #[cfg(unix)]
    process_group: i32,
    #[cfg(windows)]
    job: Option<JobObject>,
}

impl ChildGuard {
    fn try_wait(&mut self) -> Result<Option<ExitStatus>, String> {
        match self.child.as_mut() {
            Some(child) => child
                .try_wait()
                .map_err(|error| format!("cannot wait for cargo: {error}")),
            None => Ok(None),
        }
    }

    fn kill_and_wait(&mut self) -> Result<(), String> {
        #[cfg(unix)]
        terminate_process_group(self.process_group);
        #[cfg(windows)]
        if let Some(mut job) = self.job.take() {
            job.terminate_and_wait()?;
        }
        if let Some(child) = self.child.as_mut() {
            if child.try_wait().ok().flatten().is_none() {
                let _ = child.kill();
            }
            child
                .wait()
                .map_err(|error| format!("cannot reap cargo process: {error}"))?;
        }
        #[cfg(unix)]
        wait_for_process_group_exit(self.process_group);
        self.child = None;
        Ok(())
    }

    fn is_gone(&self) -> bool {
        self.child.is_none() && {
            #[cfg(windows)]
            {
                self.job.is_none()
            }
            #[cfg(not(windows))]
            {
                true
            }
        }
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.kill_and_wait();
    }
}

#[cfg(unix)]
fn signal_process_group(group: i32, signal: i32) -> i32 {
    extern "C" {
        fn kill(pid: i32, signal: i32) -> i32;
    }
    // SAFETY: process_group is the positive id of the spawned cargo process group.
    unsafe { kill(-group, signal) }
}

#[cfg(unix)]
fn terminate_process_group(group: i32) {
    const SIGKILL: i32 = 9;
    let _ = signal_process_group(group, SIGKILL);
}

#[cfg(unix)]
fn process_group_exists(group: i32) -> bool {
    signal_process_group(group, 0) == 0
}

#[cfg(unix)]
fn wait_for_process_group_exit(group: i32) {
    while process_group_exists(group) {
        thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(windows)]
struct JobObject {
    handle: HANDLE,
}

#[cfg(windows)]
impl JobObject {
    fn assign(child: &Child) -> Result<Self, String> {
        let limits = job_limits();
        // SAFETY: null security/name pointers request an unnamed default job object.
        let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if handle.is_null() {
            return Err("cannot create Windows job object".to_string());
        }
        let job = Self { handle };
        let configured = unsafe {
            SetInformationJobObject(
                job.handle,
                JobObjectExtendedLimitInformation,
                &limits as *const _ as *const _,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if configured == 0 {
            return Err("cannot configure Windows job object".to_string());
        }
        // SAFETY: child owns a valid process handle for the duration of this call.
        let assigned = unsafe { AssignProcessToJobObject(job.handle, child.as_raw_handle()) };
        if assigned == 0 {
            return Err("cannot assign cargo to Windows job object".to_string());
        }
        Ok(job)
    }

    fn terminate_and_wait(&mut self) -> Result<(), String> {
        // SAFETY: the job handle is valid and owned by this object.
        let state = unsafe { WaitForSingleObject(self.handle, 0) };
        if state == WAIT_OBJECT_0 {
            self.close();
            return Ok(());
        }
        if state != WAIT_TIMEOUT {
            self.close();
            return Err("cannot inspect Windows job object".to_string());
        }
        // SAFETY: the job handle is valid and owned by this object.
        let terminated = unsafe { TerminateJobObject(self.handle, 1) };
        if terminated == 0 {
            // SAFETY: the job handle remains valid until close below.
            let state = unsafe { WaitForSingleObject(self.handle, 0) };
            self.close();
            if state == WAIT_OBJECT_0 {
                return Ok(());
            }
            return Err("cannot terminate Windows job object".to_string());
        }
        // SAFETY: job objects are waitable until all assigned processes exit.
        let waited = unsafe { WaitForSingleObject(self.handle, INFINITE) };
        self.close();
        if waited != WAIT_OBJECT_0 {
            return Err("cannot stop all processes in Windows job object".to_string());
        }
        Ok(())
    }

    fn close(&mut self) {
        if !self.handle.is_null() {
            // SAFETY: the handle is owned by this object and closed exactly once.
            unsafe { CloseHandle(self.handle) };
            self.handle = std::ptr::null_mut();
        }
    }
}

#[cfg(windows)]
impl Drop for JobObject {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(windows)]
fn job_limits() -> JOBOBJECT_EXTENDED_LIMIT_INFORMATION {
    // SAFETY: zero is the documented default for unused job limits and counters.
    let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    limits
}

fn wait_or_interrupt(child: &mut ChildGuard) -> Result<Option<ExitStatus>, String> {
    loop {
        if INTERRUPTED.load(Ordering::SeqCst) {
            child.kill_and_wait()?;
            return Ok(None);
        }
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        thread::sleep(Duration::from_millis(100));
    }
}

#[derive(Debug, PartialEq, Eq)]
struct FileFingerprint {
    path: PathBuf,
    len: u64,
    modified: SystemTime,
}

fn project_fingerprint(project: &Path) -> Result<Vec<FileFingerprint>, String> {
    let mut files = Vec::new();
    let manifest = project.join("Cargo.toml");
    add_fingerprint(&manifest, project, &mut files)?;
    let source = project.join("src");
    if source.exists() {
        collect_source_files(&source, project, &mut files)?;
    }
    files.sort_by(|left, right| left.path.cmp(&right.path));
    Ok(files)
}

fn collect_source_files(
    directory: &Path,
    project: &Path,
    files: &mut Vec<FileFingerprint>,
) -> Result<(), String> {
    for entry in fs::read_dir(directory)
        .map_err(|error| format!("cannot watch {}: {error}", directory.display()))?
    {
        let entry = entry.map_err(|error| format!("cannot read watched entry: {error}"))?;
        let path = entry.path();
        let kind = entry
            .file_type()
            .map_err(|error| format!("cannot inspect {}: {error}", path.display()))?;
        if kind.is_dir() {
            collect_source_files(&path, project, files)?;
        } else if kind.is_file() {
            add_fingerprint(&path, project, files)?;
        }
    }
    Ok(())
}

fn add_fingerprint(
    path: &Path,
    project: &Path,
    files: &mut Vec<FileFingerprint>,
) -> Result<(), String> {
    let metadata = fs::metadata(path)
        .map_err(|error| format!("cannot inspect watched file {}: {error}", path.display()))?;
    let modified = metadata.modified().map_err(|error| {
        format!(
            "cannot read modification time for {}: {error}",
            path.display()
        )
    })?;
    files.push(FileFingerprint {
        path: path.strip_prefix(project).unwrap_or(path).to_path_buf(),
        len: metadata.len(),
        modified,
    });
    Ok(())
}

fn run_watch(project: &Path, release: bool, cargo: &OsStr) -> Result<i32, String> {
    let mut fingerprint = project_fingerprint(project)?;
    let mut child = spawn_cargo(project, release, cargo)?;
    loop {
        for _ in 0..3 {
            if INTERRUPTED.load(Ordering::SeqCst) {
                child.kill_and_wait()?;
                return Ok(0);
            }
            let _ = child.try_wait()?;
            thread::sleep(Duration::from_millis(100));
        }
        let changed = project_fingerprint(project)? != fingerprint;
        if changed {
            child.kill_and_wait()?;
            if !child.is_gone() {
                return Err("previous cargo process is still running".to_string());
            }
            fingerprint = project_fingerprint(project)?;
            child = spawn_cargo(project, release, cargo)?;
        }
    }
}

fn install_interrupt_handler() -> Result<(), String> {
    #[cfg(unix)]
    {
        extern "C" {
            fn signal(signal: i32, handler: extern "C" fn(i32)) -> usize;
        }
        extern "C" fn handle_interrupt(_: i32) {
            INTERRUPTED.store(true, Ordering::SeqCst);
        }
        const SIGINT: i32 = 2;
        // SAFETY: the handler only stores to a static atomic flag.
        let previous = unsafe { signal(SIGINT, handle_interrupt) };
        if previous == usize::MAX {
            return Err("cannot install Ctrl-C handler".to_string());
        }
    }
    #[cfg(windows)]
    {
        type Handler = unsafe extern "system" fn(u32) -> i32;
        #[link(name = "kernel32")]
        extern "system" {
            fn SetConsoleCtrlHandler(handler: Option<Handler>, add: i32) -> i32;
        }
        unsafe extern "system" fn handle_interrupt(event: u32) -> i32 {
            if event == 0 || event == 1 {
                INTERRUPTED.store(true, Ordering::SeqCst);
                1
            } else {
                0
            }
        }
        // SAFETY: the callback only stores to a static atomic flag.
        let installed = unsafe { SetConsoleCtrlHandler(Some(handle_interrupt), 1) };
        if installed == 0 {
            return Err("cannot install Ctrl-C handler".to_string());
        }
    }
    Ok(())
}

fn run_new(args: &[OsString]) -> Result<(), String> {
    if args
        .iter()
        .any(|arg| arg.as_os_str() == OsStr::new("--help") || arg.as_os_str() == OsStr::new("-h"))
    {
        println!("{NEW_USAGE}");
        return Ok(());
    }

    let mut name = None;
    let mut directory = None;
    let mut index = 0;
    while index < args.len() {
        if args[index].as_os_str() == OsStr::new("--dir") {
            if directory.is_some() {
                return Err("`--dir` may only be supplied once".to_string());
            }
            index += 1;
            let Some(path) = args.get(index) else {
                return Err("`--dir` requires a path".to_string());
            };
            directory = Some(PathBuf::from(path));
        } else if let Some(argument) = args[index].to_str() {
            if argument.starts_with('-') {
                return Err(format!("unknown option `{argument}`\n{NEW_USAGE}"));
            }
            if name.is_some() {
                return Err(format!(
                    "unexpected extra argument `{argument}`\n{NEW_USAGE}"
                ));
            }
            name = Some(argument.to_string());
        } else {
            return Err("project name must be valid UTF-8".to_string());
        }
        index += 1;
    }

    let Some(name) = name else {
        return Err(format!("missing project name\n{NEW_USAGE}"));
    };
    validate_project_name(&name)?;
    // `--dir` is the parent directory, not the project directory: the project is
    // always created inside a folder named after it.
    let target = match directory {
        Some(parent) => parent.join(&name),
        None => PathBuf::from(&name),
    };
    let workspace = workspace_root();
    create_project(&name, &target, workspace.as_deref())?;
    println!("Created `{name}` at {}", target.display());
    Ok(())
}

fn valid_crate_name(name: &str) -> bool {
    let mut characters = name.chars();
    let Some(first) = characters.next() else {
        return false;
    };
    (first == '_' || first.is_ascii_alphabetic())
        && characters.all(|character| character == '_' || character.is_ascii_alphanumeric())
        && name != "_"
        && !KEYWORDS.contains(&name)
}

fn validate_project_name(name: &str) -> Result<(), String> {
    if valid_crate_name(name) {
        Ok(())
    } else {
        Err(format!(
            "invalid project name `{name}`: use an ASCII Rust crate identifier"
        ))
    }
}

/// Locates the RIH workspace when this binary runs from a repository checkout
/// (or `cargo run -p rih-cli`). Returns `None` for an installed binary
/// (`cargo install rih-cli`), where scaffolding switches to registry versions.
fn workspace_root() -> Option<PathBuf> {
    find_workspace(Path::new(env!("CARGO_MANIFEST_DIR")))
}

fn find_workspace(manifest_dir: &Path) -> Option<PathBuf> {
    let root = manifest_dir.join("../..").canonicalize().ok()?;
    (root.join("crates/rih/Cargo.toml").is_file()
        && root.join("crates/rih-desktop/Cargo.toml").is_file())
    .then_some(root)
}

fn create_project(name: &str, target: &Path, workspace: Option<&Path>) -> Result<(), String> {
    validate_project_name(name)?;
    if target.exists() {
        if !target.is_dir() {
            return Err(format!(
                "target exists and is not a directory: {}",
                target.display()
            ));
        }
        let mut entries = fs::read_dir(target)
            .map_err(|error| format!("cannot inspect {}: {error}", target.display()))?;
        if entries.next().is_some() {
            return Err(format!(
                "refusing to create a project in a non-empty directory: {}",
                target.display()
            ));
        }
    }
    fs::create_dir_all(target)
        .map_err(|error| format!("cannot create {}: {error}", target.display()))?;
    fs::create_dir_all(target.join("src"))
        .map_err(|error| format!("cannot create source directory: {error}"))?;

    let project_dir = target
        .canonicalize()
        .map_err(|error| format!("cannot resolve {}: {error}", target.display()))?;
    // Inside a repository checkout use relative path dependencies; an installed
    // CLI points at the published crate versions instead.
    let (rih_dep, desktop_dep) = match workspace {
        Some(workspace) => {
            let workspace = workspace
                .canonicalize()
                .map_err(|error| format!("cannot resolve RIH workspace: {error}"))?;
            let rih_path = relative_path(&project_dir, &workspace.join("crates/rih"))?;
            let desktop_path = relative_path(&project_dir, &workspace.join("crates/rih-desktop"))?;
            (
                format!("{{ path = {} }}", toml_string(&rih_path)),
                format!("{{ path = {} }}", toml_string(&desktop_path)),
            )
        }
        None => (
            toml_string(PUBLISHED_RIH_VERSION),
            toml_string(PUBLISHED_RIH_VERSION),
        ),
    };
    let cargo = CARGO_TEMPLATE
        .replace("__RIH_PROJECT_NAME__", &toml_string(name))
        .replace("__RIH_DEP__", &rih_dep)
        .replace("__RIH_DESKTOP_DEP__", &desktop_dep);

    write_file(&project_dir.join("Cargo.toml"), &cargo)?;
    write_file(&project_dir.join("src/main.rs"), MAIN_TEMPLATE)?;
    write_file(&project_dir.join(".gitignore"), GITIGNORE_TEMPLATE)?;
    write_file(&project_dir.join("README.md"), README_TEMPLATE)?;
    Ok(())
}

fn write_file(path: &Path, contents: &str) -> Result<(), String> {
    fs::write(path, contents).map_err(|error| format!("cannot write {}: {error}", path.display()))
}

fn relative_path(from: &Path, to: &Path) -> Result<String, String> {
    let from = strip_verbatim(
        from.canonicalize()
            .map_err(|error| format!("cannot resolve project directory: {error}"))?,
    );
    let to = strip_verbatim(
        to.canonicalize()
            .map_err(|error| format!("cannot resolve dependency path: {error}"))?,
    );
    let from_parts = from.components().collect::<Vec<Component<'_>>>();
    let to_parts = to.components().collect::<Vec<Component<'_>>>();
    if let (Some(Component::Prefix(from_prefix)), Some(Component::Prefix(to_prefix))) =
        (from_parts.first(), to_parts.first())
    {
        if from_prefix != to_prefix {
            return manifest_path(&to);
        }
    }
    let common = from_parts
        .iter()
        .zip(&to_parts)
        .take_while(|(left, right)| left == right)
        .count();
    let mut relative = PathBuf::new();
    for _ in common..from_parts.len() {
        relative.push("..");
    }
    for component in &to_parts[common..] {
        relative.push(component.as_os_str());
    }
    if relative.as_os_str().is_empty() {
        relative.push(".");
    }
    manifest_path(&relative)
}

/// Removes the Windows verbatim prefix (`\\?\` or `\\?\UNC\`) that
/// `canonicalize` adds, because a manifest path containing `//?/` is invalid.
fn strip_verbatim(path: PathBuf) -> PathBuf {
    const VERBATIM_UNC: &str = "\\\\?\\UNC\\";
    const VERBATIM: &str = "\\\\?\\";
    let Some(text) = path.to_str() else {
        return path;
    };
    if let Some(rest) = text.strip_prefix(VERBATIM_UNC) {
        return PathBuf::from(format!("\\\\{rest}"));
    }
    match text.strip_prefix(VERBATIM) {
        Some(rest) => PathBuf::from(rest),
        None => path,
    }
}

fn manifest_path(path: &Path) -> Result<String, String> {
    path.to_str()
        .map(|path| path.replace('\\', "/"))
        .ok_or_else(|| "dependency path must be valid UTF-8 for Cargo.toml".to_string())
}

fn toml_string(value: &str) -> String {
    let mut quoted = String::from("\"");
    for character in value.chars() {
        match character {
            '\\' => quoted.push_str("\\\\"),
            '\"' => quoted.push_str("\\\""),
            '\n' => quoted.push('\n'),
            '\r' => quoted.push_str("\\r"),
            '\t' => quoted.push_str("\\t"),
            character if character.is_control() => {
                quoted.push_str(&format!("\\u{:04X}", character as u32));
            }
            character => quoted.push(character),
        }
    }
    quoted.push('\"');
    quoted
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn temp_dir() -> PathBuf {
        static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
        let path = env::temp_dir().join(format!(
            "rih-cli-test-{}-{}",
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn section_value<'a>(manifest: &'a str, section: &str, key: &str) -> Option<&'a str> {
        let mut current_section = "";
        for line in manifest.lines().map(str::trim) {
            if line.starts_with('[') && line.ends_with(']') {
                current_section = &line[1..line.len() - 1];
            } else if current_section == section {
                if let Some((found_key, value)) = line.split_once('=') {
                    if found_key.trim() == key {
                        return Some(value.trim());
                    }
                }
            }
        }
        None
    }

    fn project_files(root: &Path) -> BTreeSet<String> {
        let mut files = BTreeSet::new();
        for entry in fs::read_dir(root).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                for child in fs::read_dir(&path).unwrap() {
                    let child = child.unwrap().path();
                    files.insert(
                        child
                            .strip_prefix(root)
                            .unwrap()
                            .to_string_lossy()
                            .replace('\\', "/"),
                    );
                }
            } else {
                files.insert(path.file_name().unwrap().to_string_lossy().into_owned());
            }
        }
        files
    }

    #[test]
    fn scaffold_writes_expected_files_and_hand_checkable_manifest() {
        let temp = temp_dir();
        let project = temp.join("sample_app");
        fs::create_dir(&project).unwrap();
        let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        create_project("sample_app", &project, Some(&workspace)).unwrap();

        assert_eq!(
            project_files(&project),
            BTreeSet::from([
                ".gitignore".to_string(),
                "Cargo.toml".to_string(),
                "README.md".to_string(),
                "src/main.rs".to_string(),
            ])
        );
        let manifest = fs::read_to_string(project.join("Cargo.toml")).unwrap();
        assert_eq!(
            section_value(&manifest, "package", "name"),
            Some("\"sample_app\"")
        );
        assert_eq!(
            section_value(&manifest, "package", "version"),
            Some("\"0.1.0\"")
        );
        assert_eq!(
            section_value(&manifest, "package", "edition"),
            Some("\"2021\"")
        );
        for dependency in ["rih", "rih-desktop"] {
            let value = section_value(&manifest, "dependencies", dependency).unwrap();
            let path = value
                .strip_prefix("{ path = \"")
                .and_then(|value| value.strip_suffix("\" }"))
                .expect("dependency must be a valid inline path table");
            assert!(project.join(path).join("Cargo.toml").is_file());
        }
        assert_eq!(
            fs::read_to_string(project.join(".gitignore")).unwrap(),
            "/target\n"
        );
        assert_eq!(
            fs::read_to_string(project.join("README.md"))
                .unwrap()
                .lines()
                .count(),
            4
        );
        assert!(fs::read_to_string(project.join("src/main.rs"))
            .unwrap()
            .contains("Dynamic::new"));

        fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn installed_cli_scaffolds_against_registry_versions_without_a_workspace() {
        let temp = temp_dir();
        let project = temp.join("registry_app");
        create_project("registry_app", &project, None).unwrap();
        let manifest = fs::read_to_string(project.join("Cargo.toml")).unwrap();
        assert_eq!(
            section_value(&manifest, "dependencies", "rih"),
            Some("\"0.1.0-alpha.1\""),
            "installed CLI must use published crate versions: {manifest}"
        );
        assert_eq!(
            section_value(&manifest, "dependencies", "rih-desktop"),
            Some("\"0.1.0-alpha.1\"")
        );
        assert!(!manifest.contains("path ="));
        fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn find_workspace_returns_none_outside_a_checkout() {
        let temp = temp_dir();
        assert_eq!(find_workspace(&temp), None);
        fs::remove_dir_all(temp).unwrap();
        let checkout = Path::new(env!("CARGO_MANIFEST_DIR"));
        assert!(find_workspace(checkout).is_some());
    }

    #[test]
    fn invalid_crate_identifiers_are_rejected() {
        let temp = temp_dir();
        for name in ["", "bad-name", "9starts_with_digit", "has space", "fn", "_"] {
            assert!(!valid_crate_name(name), "accepted invalid name {name:?}");
            assert!(
                create_project(name, &temp.join("output"), Some(Path::new(".")))
                    .unwrap_err()
                    .contains("invalid project name")
            );
        }
        fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn existing_nonempty_directory_is_refused_without_changes() {
        let temp = temp_dir();
        let project = temp.join("existing");
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("keep.txt"), "untouched").unwrap();
        let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");

        let error = create_project("sample_app", &project, Some(&workspace)).unwrap_err();

        assert!(error.contains("non-empty directory"));
        assert_eq!(
            fs::read_to_string(project.join("keep.txt")).unwrap(),
            "untouched"
        );
        assert!(!project.join("Cargo.toml").exists());
        fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn manifest_never_contains_a_verbatim_windows_prefix() {
        let temp = temp_dir();
        let project = temp.join("sample_app");
        let workspace = workspace_root();
        create_project("sample_app", &project, workspace.as_deref()).unwrap();
        let manifest = fs::read_to_string(project.join("Cargo.toml")).unwrap();
        assert!(
            !manifest.contains("//?"),
            "verbatim prefix leaked: {manifest}"
        );
        assert!(
            !manifest.contains("\\\\?\\"),
            "verbatim prefix leaked: {manifest}"
        );
        fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn strip_verbatim_removes_windows_prefixes() {
        let plain = strip_verbatim(PathBuf::from(r"\\?\D:\work\rih"));
        assert_eq!(plain, PathBuf::from(r"D:\work\rih"));
        let unc = strip_verbatim(PathBuf::from(r"\\?\UNC\server\share\rih"));
        assert_eq!(unc, PathBuf::from(r"\\server\share\rih"));
        let untouched = strip_verbatim(PathBuf::from(r"D:\work\rih"));
        assert_eq!(untouched, PathBuf::from(r"D:\work\rih"));
    }

    #[test]
    fn dir_option_is_a_parent_not_the_project_directory() {
        let temp = temp_dir();
        let parent = temp.join("parent");
        fs::create_dir_all(&parent).unwrap();
        let project = parent.join("sample_app");
        let workspace = workspace_root();
        create_project("sample_app", &project, workspace.as_deref()).unwrap();
        assert!(project.join("Cargo.toml").is_file());
        assert!(!parent.join("Cargo.toml").exists());
        fs::remove_dir_all(temp).unwrap();
    }

    fn args(values: &[&str]) -> Vec<OsString> {
        values.iter().map(OsString::from).collect()
    }

    #[test]
    fn run_arguments_parse_and_reject_unknown_or_duplicate_options() {
        assert_eq!(
            parse_run_args(&args(&["--release", "--path", "app", "--watch"])).unwrap(),
            RunOptions {
                release: true,
                path: Some(PathBuf::from("app")),
                watch: true,
                help: false,
            }
        );
        assert!(parse_run_args(&args(&["--release", "--release"])).is_err());
        assert!(parse_run_args(&args(&["--path"])).is_err());
        assert!(parse_run_args(&args(&["--unknown"])).is_err());
        assert!(parse_run_args(&args(&["--help", "--watch"])).is_err());
    }

    #[test]
    fn project_root_resolution_uses_cwd_or_given_path() {
        let temp = temp_dir();
        let cwd = temp.join("cwd");
        let project = cwd.join("nested");
        fs::create_dir_all(&project).unwrap();
        fs::write(cwd.join("Cargo.toml"), "[package]\n").unwrap();
        fs::write(project.join("Cargo.toml"), "[package]\n").unwrap();
        assert_eq!(
            resolve_project_root(None, &cwd).unwrap(),
            cwd.canonicalize().unwrap()
        );
        assert_eq!(
            resolve_project_root(Some(Path::new("nested")), &cwd).unwrap(),
            project.canonicalize().unwrap()
        );
        fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn project_fingerprint_detects_new_and_changed_source_files() {
        let temp = temp_dir();
        fs::write(temp.join("Cargo.toml"), "[package]\nname='x'\n").unwrap();
        fs::create_dir_all(temp.join("src/nested")).unwrap();
        let initial = project_fingerprint(&temp).unwrap();
        fs::write(temp.join("src/nested/main.rs"), "fn main() {}\n").unwrap();
        let added = project_fingerprint(&temp).unwrap();
        assert_ne!(initial, added);
        fs::write(
            temp.join("src/nested/main.rs"),
            "fn main() { println!(\"changed\"); }\n",
        )
        .unwrap();
        let changed = project_fingerprint(&temp).unwrap();
        assert_ne!(added, changed);
        fs::remove_dir_all(temp).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn cargo_program_is_injectable_and_child_status_is_returned() {
        use std::os::unix::fs::PermissionsExt;

        let temp = temp_dir();
        let project = temp.join("project");
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("Cargo.toml"), "[package]\n").unwrap();
        let args_file = temp.join("args.txt");
        let stub = temp.join("cargo-stub");
        let script = format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > {}\nexit 7\n",
            args_file.display()
        );
        fs::write(&stub, script).unwrap();
        let mut permissions = fs::metadata(&stub).unwrap().permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&stub, permissions).unwrap();
        let options = RunOptions {
            release: true,
            path: Some(project.clone()),
            ..RunOptions::default()
        };
        let status = run_project(&options, stub.as_os_str()).unwrap();
        assert_eq!(status, 7);
        assert_eq!(fs::read_to_string(args_file).unwrap(), "run\n--release\n");
        fs::remove_dir_all(temp).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn shutdown_kills_and_waits_for_the_entire_process_group() {
        use std::os::unix::fs::PermissionsExt;

        let temp = temp_dir();
        let project = temp.join("project");
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("Cargo.toml"), "[package]\n").unwrap();
        let stub = temp.join("cargo-tree-stub");
        fs::write(&stub, "#!/bin/sh\nsleep 30 &\nwait\n").unwrap();
        let mut permissions = fs::metadata(&stub).unwrap().permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&stub, permissions).unwrap();

        let mut child = spawn_cargo(&project, false, stub.as_os_str()).unwrap();
        let group = child.process_group;
        assert!(process_group_exists(group));
        child.kill_and_wait().unwrap();

        assert!(child.is_gone());
        assert!(!process_group_exists(group));
        fs::remove_dir_all(temp).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn job_object_policy_kills_members_when_rih_closes() {
        assert_eq!(
            job_limits().BasicLimitInformation.LimitFlags,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        );
    }

    #[test]
    fn doctor_help_and_unknown_arguments_are_handled() {
        assert_eq!(run_doctor(&args(&["--help"])).unwrap(), 0);
        assert!(run_doctor(&args(&["--unknown"])).is_err());
    }

    #[test]
    fn doctor_report_prints_fix_commands_for_missing_requirements() {
        let snapshot = DoctorSnapshot::default();
        let (report, ready) = format_doctor_report(&snapshot, DoctorPlatform::Linux, false);

        assert!(!ready);
        assert!(report.contains("cargo: missing\n  Fix: curl --proto"));
        assert!(report.contains("rustc: missing\n  Fix: curl --proto"));
        assert!(report.contains("rustup targets: unavailable\n  Fix: curl --proto"));
        assert!(report.contains("linker: missing\n  Fix: sudo apt-get update"));
        assert!(report.contains("Fix: rustup target add wasm32-unknown-unknown"));
    }

    #[test]
    fn doctor_report_lists_versions_targets_and_linker_when_present() {
        let snapshot = DoctorSnapshot {
            cargo_version: Some("cargo 1.80.0".to_string()),
            rustc_version: Some("rustc 1.80.0".to_string()),
            rustup_targets: Some(vec![
                "x86_64-unknown-linux-gnu".to_string(),
                "wasm32-unknown-unknown".to_string(),
            ]),
            linker: Some("GNU toolchain (gcc; GNU ld)".to_string()),
            system_font_count: Some(12),
        };
        let (report, ready) = format_doctor_report(&snapshot, DoctorPlatform::Linux, true);

        assert!(ready);
        assert!(report.contains("cargo: cargo 1.80.0"));
        assert!(report.contains("rustc: rustc 1.80.0"));
        assert!(report.contains("system fonts: found (12 found)"));
        assert!(report.contains("x86_64-unknown-linux-gnu, wasm32-unknown-unknown"));
        assert!(report.contains("linker: GNU toolchain"));
        assert!(report.contains("wasm32-unknown-unknown: installed"));
        assert!(!report.contains("Fix:"));
    }

    #[test]
    fn doctor_fix_commands_match_host_toolchain_choices() {
        assert_eq!(
            component_fix("rustc", DoctorPlatform::Windows, true),
            "rustup toolchain install stable --component rustc"
        );
        assert!(linker_fix(DoctorPlatform::Windows).contains("Microsoft.VisualStudio"));
        assert_eq!(
            linker_fix(DoctorPlatform::MacOs),
            "brew install gcc binutils"
        );
    }

    #[test]
    fn render_requires_a_png_snapshot_path() {
        assert_eq!(run_render(&args(&["--help"])).unwrap(), 0);
        assert!(run_render(&args(&[])).is_err());
        assert!(run_render(&args(&["--snapshot"])).is_err());
        assert!(run_render(&args(&["--snapshot", "scene.jpg"])).is_err());
        assert!(run_render(&args(&["--snapshot", "scene.png", "extra"])).is_err());
    }

    #[test]
    fn render_command_writes_the_demo_png() {
        let temp = temp_dir();
        let output = temp.join("scene.png");
        let output_arg = output.to_str().unwrap();

        assert_eq!(
            execute(args(&["render", "--snapshot", output_arg])).unwrap(),
            0
        );
        assert_eq!(fs::read(&output).unwrap(), snapshot::render_demo_png());
        fs::remove_dir_all(temp).unwrap();
    }
}
