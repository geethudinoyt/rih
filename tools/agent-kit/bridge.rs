// Local bridge between the arena and this machine.
//
// The arena can write code but cannot compile. The automation that drives it
// can talk HTTP but has no shell. This process is the missing link: it runs the
// gate, merges what is green, and exposes the result as JSON on localhost.
//
//   GET /health   -> {"ok":true}
//   GET /status   -> repo state (main sha, agent branches)
//   GET /sync     -> starts a background sync if idle, returns the last result
//   GET /prompt   -> the fix prompt for whatever came back red, as text
//
// Build (no crates, no cargo):
//   rustc -O tools/agent-kit/bridge.rs -o tools/agent-kit/bridge.exe
//   tools/agent-kit/bridge.exe

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

const REPO: &str = r"D:\games\rih-dev\rih";
const GATE: &str = r"C:\Users\asus\Documents\Default Project\rih-toolkit\scripts\gate.ps1";
const PORT: u16 = 7878;
const MAX_BRANCHES: usize = 6;

#[derive(Default, Clone)]
struct State {
    running: bool,
    merged: Vec<String>,
    red: Vec<String>,
    prompt: String,
    note: String,
    finished: bool,
}

fn main() {
    let state = Arc::new(Mutex::new(State::default()));
    let listener = match TcpListener::bind(("127.0.0.1", PORT)) {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("bridge: cannot bind 127.0.0.1:{PORT}: {error}");
            std::process::exit(1);
        }
    };
    println!("bridge: listening on http://127.0.0.1:{PORT}");
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let state = Arc::clone(&state);
                thread::spawn(move || handle(stream, state));
            }
            Err(error) => eprintln!("bridge: accept failed: {error}"),
        }
    }
}

fn handle(mut stream: TcpStream, state: Arc<Mutex<State>>) {
    let mut buffer = [0u8; 4096];
    let read = stream.read(&mut buffer).unwrap_or(0);
    let request = String::from_utf8_lossy(&buffer[..read]);
    let path = request
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .unwrap_or("/");

    let body = match path {
        "/health" => "{\"ok\":true}".to_string(),
        "/status" => status_json(),
        "/sync" => sync(&state),
        "/prompt" => {
            let guard = state.lock().unwrap();
            if guard.prompt.is_empty() {
                "no prompt: nothing red".to_string()
            } else {
                guard.prompt.clone()
            }
        }
        _ => "{\"error\":\"unknown route\",\"routes\":[\"/health\",\"/status\",\"/sync\",\"/prompt\"]}"
            .to_string(),
    };

    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

fn status_json() -> String {
    let head = run("git", &["-C", REPO, "rev-parse", "--short", "HEAD"]);
    let mut branches = Vec::new();
    if let Ok(text) = run_output("git", &["-C", REPO, "for-each-ref", "--format=%(refname:short)", "refs/remotes/origin/agent/*"]) {
        for line in text.lines() {
            if let Some(name) = line.trim().strip_prefix("origin/") {
                if !name.is_empty() {
                    branches.push(name.to_string());
                }
            }
        }
    }
    format!(
        "{{\"main\":\"{}\",\"agent_branches\":{},\"count\":{}}}",
        escape(&head),
        json_list(&branches),
        branches.len()
    )
}

fn sync(state: &Arc<Mutex<State>>) -> String {
    {
        let mut guard = state.lock().unwrap();
        if !guard.running {
            guard.running = true;
            guard.finished = false;
            let state = Arc::clone(state);
            thread::spawn(move || run_sync(state));
        }
        return format!(
            "{{\"running\":true,\"merged\":{},\"red\":{},\"note\":\"{}\"}}",
            json_list(&guard.merged),
            json_list(&guard.red),
            escape(&guard.note)
        );
    }
}

fn run_sync(state: Arc<Mutex<State>>) {
    let mut merged = Vec::new();
    let mut red = Vec::new();

    let _ = run_output("git", &["-C", REPO, "fetch", "origin", "--prune"]);
    let branches = agent_branches();

    for branch in branches.iter().take(MAX_BRANCHES) {
        let _ = run_output("git", &["-C", REPO, "checkout", "-q", "-f", "-B", branch, &format!("origin/{branch}")]);
        let rebase = run_output("git", &["-C", REPO, "rebase", "origin/main"]);
        if rebase.is_err() {
            let _ = run_output("git", &["-C", REPO, "rebase", "--abort"]);
            red.push(branch.clone());
            let _ = run_output("git", &["-C", REPO, "checkout", "-q", "-f", "main"]);
            continue;
        }
        let gate = Command::new("powershell")
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", GATE])
            .output();
        let green = gate.map(|out| out.status.success()).unwrap_or(false);
        if green {
            let _ = run_output("git", &["-C", REPO, "checkout", "-q", "main"]);
            let merge = run_output("git", &["-C", REPO, "merge", "--ff-only", branch]);
            if merge.is_ok() {
                let _ = run_output("git", &["-C", REPO, "push", "origin", "main"]);
                let _ = run_output("git", &["-C", REPO, "push", "origin", "--delete", branch]);
                merged.push(branch.clone());
            } else {
                red.push(branch.clone());
            }
        } else {
            red.push(branch.clone());
        }
        let _ = run_output("git", &["-C", REPO, "checkout", "-q", "-f", "main"]);
    }

    let prompt = if red.is_empty() {
        String::new()
    } else {
        build_prompt(&red)
    };
    let log = std::fs::read_to_string(r"D:\games\rih-dev\gate.log").unwrap_or_default();
    let tail: Vec<&str> = log
        .lines()
        .filter(|line| line.starts_with("error") || line.contains("FAIL"))
        .take(8)
        .collect();

    let mut guard = state.lock().unwrap();
    guard.running = false;
    guard.finished = true;
    guard.merged = merged;
    guard.red = red;
    guard.prompt = prompt.clone();
    guard.note = if tail.is_empty() { "no errors captured".to_string() } else { tail.join(" | ") };
}

fn agent_branches() -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(text) = run_output(
        "git",
        &["-C", REPO, "for-each-ref", "--format=%(refname:short)", "refs/remotes/origin/agent/*"],
    ) {
        for line in text.lines() {
            if let Some(name) = line.trim().strip_prefix("origin/") {
                if !name.is_empty() {
                    out.push(name.to_string());
                }
            }
        }
    }
    out
}

fn build_prompt(red: &[String]) -> String {
    let log = std::fs::read_to_string(r"D:\games\rih-dev\gate.log").unwrap_or_default();
    let mut lines = Vec::new();
    lines.push("git fetch origin --prune && git reset --hard origin/main && bash tools/agent-kit/sandbox-boot.sh".to_string());
    lines.push(String::new());
    lines.push("The gate failed on a real build. Fix exactly these, one commit each, then push the same branches.".to_string());
    for branch in red {
        lines.push(format!("## {branch}"));
    }
    for line in log.lines() {
        if line.starts_with("error") || line.contains("Diff in") || line.contains("panicked") {
            lines.push(line.to_string());
        }
        if lines.len() > 18 {
            break;
        }
    }
    lines.push("Rules: no new dependencies, no line over 100 characters, never push to main.".to_string());
    let text = lines.join("\n");
    let _ = std::fs::write(r"D:\games\rih-dev\rih\next-prompt.txt", &text);
    text
}

fn run(program: &str, args: &[&str]) -> String {
    Command::new(program)
        .args(args)
        .output()
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .unwrap_or_default()
}

fn run_output(program: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(program)
        .args(args)
        .output()
        .map_err(|error| error.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).to_string())
    }
}

fn json_list(items: &[String]) -> String {
    let parts: Vec<String> = items.iter().map(|item| format!("\"{}\"", escape(item))).collect();
    format!("[{}]", parts.join(","))
}

fn escape(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', " ")
        .replace('\r', " ")
}

#[allow(dead_code)]
fn idle() {
    thread::sleep(Duration::from_millis(10));
}
