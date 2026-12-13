# RIH continuation kit

Everything needed to keep the **RIH (Rust Interface Harness)** project moving
without losing work, without blowing the sandbox budget, and without burning
through the agent's rate limit.

## The three rules this kit enforces

1. **GitHub is the only source of truth.** A sandbox is disposable. If it is not
   committed *and pushed*, it does not exist.
2. **The sandbox never builds.** It edits, commits and pushes. GitHub Actions is
   the build/verify machine. Building inside the sandbox is what produced
   884 MB / 11,164 files and got 9,635 files silently dropped.
3. **One turn = one task = one push.** Big turns get rate limited, get killed,
   and lose context. Small turns survive anything.

## Files

| File | Purpose |
|---|---|
| `BOOTSTRAP.md` | Standing rules. Paste at the top of every new agent session. |
| `../../docs/BACKLOG.md` | Canonical ordered milestone list (in the repo, not here). |
| `PROMPTS.md` | Copy-paste turn prompts (open, loop, recover, review, CI-red, release). |
| `templates/STATUS.md` | Template for `docs/STATUS.md`, the file the agent maintains. |
| `scripts/rih.sh` | `budget` / `sync` / `gate` / `status` / `new` for Linux sandboxes and CI. |
| `scripts/bootstrap.ps1` | After an OS reinstall: toolchain + clone + gate, one command. |
| `scripts/install-d.ps1` | Rust + Git into `D:\games\rih-dev` (no admin, C: untouched). |
| `scripts/gate.ps1` | Windows quality gate: fmt, clippy, tests, wasm. |
| `scripts/setup-windows.ps1` | Machine-wide install via winget (needs admin). |

## Usage

First session (new project state):

```
1. Put BACKLOG.md and templates/STATUS.md into the repo (docs/BACKLOG.md, docs/STATUS.md).
2. Paste BOOTSTRAP.md as the first message.
3. Paste PROMPT P1. Repeat P1 until the backlog is empty.
```

Every later session: paste `PROMPTS.md` → **P2 (recover)** then **P1**.

When the agent says "done", run **P3 (review)** before believing it.

## Sandbox budget cheat-sheet

```bash
export CARGO_TARGET_DIR=/tmp/rih-target   # never inside the workspace
find . -path ./.git -prune -o -type f -print | wc -l   # keep < 8000
du -sh .                                                # keep < 60 MB
```

Hard limits on the chat workspace: **128 MB / 10,000 files**. Over that, files
are dropped without error. `target/` alone is 3-8 GB.

| `bridge.rs` | Local HTTP bridge on 127.0.0.1:7878: /health /status /sync /prompt. Build: `rustc -O tools/agent-kit/bridge.rs -o tools/agent-kit/bridge.exe` |
