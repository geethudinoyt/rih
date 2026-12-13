use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;

const TOP_USAGE: &str = "Usage:\n  rih new <name> [--dir <parent>]\n  rih --help";
const NEW_USAGE: &str = concat!(
    "Usage: rih new <name> [--dir <parent>]\n\n",
    "Creates a starter desktop application.\n",
    "  <name>          project name and destination folder name\n",
    "  --dir <parent>  parent directory to create the project in (default: cwd)"
);
const CARGO_TEMPLATE: &str = include_str!("../templates/Cargo.toml");
const MAIN_TEMPLATE: &str = include_str!("../templates/main.rs");
const GITIGNORE_TEMPLATE: &str = include_str!("../templates/.gitignore");
const README_TEMPLATE: &str = include_str!("../templates/README.md");
const KEYWORDS: &[&str] = &[
    "as", "async", "await", "become", "box", "break", "const", "continue", "crate", "do", "dyn",
    "else", "enum", "extern", "false", "final", "fn", "for", "if", "impl", "in", "let", "loop",
    "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "ref", "return", "self",
    "Self", "static", "struct", "super", "trait", "true", "try", "type", "typeof", "unsafe",
    "unsized", "use", "virtual", "where", "while", "yield",
];

fn main() -> ExitCode {
    match execute(env::args_os().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("rih: {message}");
            ExitCode::FAILURE
        }
    }
}

fn execute(args: Vec<OsString>) -> Result<(), String> {
    let Some(command) = args.first() else {
        println!("{TOP_USAGE}");
        return Ok(());
    };
    if command.as_os_str() == OsStr::new("--help") || command.as_os_str() == OsStr::new("-h") {
        println!("{TOP_USAGE}");
        return Ok(());
    }
    if command.as_os_str() == OsStr::new("new") {
        return run_new(&args[1..]);
    }
    Err(format!(
        "unknown command `{}`\n{TOP_USAGE}",
        command.to_string_lossy()
    ))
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
    let workspace = workspace_root()?;
    create_project(&name, &target, &workspace)?;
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

fn workspace_root() -> Result<PathBuf, String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let root = root
        .canonicalize()
        .map_err(|error| format!("cannot locate the RIH workspace: {error}"))?;
    if !root.join("crates/rih/Cargo.toml").is_file()
        || !root.join("crates/rih-desktop/Cargo.toml").is_file()
    {
        return Err("the RIH workspace crates are missing beside this CLI".to_string());
    }
    Ok(root)
}

fn create_project(name: &str, target: &Path, workspace: &Path) -> Result<(), String> {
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
    let workspace = workspace
        .canonicalize()
        .map_err(|error| format!("cannot resolve RIH workspace: {error}"))?;
    let rih_path = relative_path(&project_dir, &workspace.join("crates/rih"))?;
    let desktop_path = relative_path(&project_dir, &workspace.join("crates/rih-desktop"))?;
    let cargo = CARGO_TEMPLATE
        .replace("__RIH_PROJECT_NAME__", &toml_string(name))
        .replace("__RIH_CRATE_PATH__", &toml_string(&rih_path))
        .replace("__RIH_DESKTOP_PATH__", &toml_string(&desktop_path));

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
            '\n' => quoted.push_str("\\n"),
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
        create_project("sample_app", &project, &workspace).unwrap();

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
            3
        );
        assert!(fs::read_to_string(project.join("src/main.rs"))
            .unwrap()
            .contains("CounterText"));

        fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn invalid_crate_identifiers_are_rejected() {
        let temp = temp_dir();
        for name in ["", "bad-name", "9starts_with_digit", "has space", "fn", "_"] {
            assert!(!valid_crate_name(name), "accepted invalid name {name:?}");
            assert!(create_project(name, &temp.join("output"), Path::new("."))
                .unwrap_err()
                .contains("invalid project name"));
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

        let error = create_project("sample_app", &project, &workspace).unwrap_err();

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
        let workspace = workspace_root().unwrap();
        create_project("sample_app", &project, &workspace).unwrap();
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
        let workspace = workspace_root().unwrap();
        create_project("sample_app", &project, &workspace).unwrap();
        assert!(project.join("Cargo.toml").is_file());
        assert!(!parent.join("Cargo.toml").exists());
        fs::remove_dir_all(temp).unwrap();
    }
}
