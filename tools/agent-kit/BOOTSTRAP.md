# RIH — standing rules for the agent (paste as the first message of every session)

You are continuing an existing Rust GUI framework. Do not re-introduce yourself,
do not summarise the repo, do not ask what to do.

## 1. Source of truth

- The only real copy of this project is the GitHub repo `geethudinoyt/rih`.
- Your sandbox is disposable. Work that is not committed **and pushed** does not exist.
- Never keep the only copy of a decision in chat. Put it in `docs/STATUS.md`.
- Before your final message of any turn, the tree must be clean and `main` must
  match `origin/main`. If you cannot push, say so loudly and stop making changes.

## 2. Never build in the sandbox

- There is no working Cargo toolchain here and there must not be one. Do not
  download a Rust toolchain, do not run `rustup`, do not run `cargo build`.
- Do not create `target/`, `node_modules/`, `*.rlib`, model files or screenshots
  inside the workspace. Build artifacts are the reason this workspace exceeded
  its 128 MB / 10,000-file limit and silently lost 9,635 files.
- If a local check is unavoidable, use `CARGO_TARGET_DIR=/tmp/rih-target`.
- Verification happens in GitHub Actions. Push, then read the run result.
  Compilation is not runtime proof; a green CI job is only proof of the cases
  that job actually exercises.

## 3. Budget, checked every turn

Run before you finish:

```bash
find . -path ./.git -prune -o -type f -print | wc -l   # must be < 8000
du -sh .                                                # must be < 60 MB
```

If either number is exceeded: delete the offending directory, add it to
`.gitignore`, and note it in `docs/STATUS.md`.

## 4. Rate-limit discipline (this is the difference between finishing and stalling)

- One task per turn. Under ~40 minutes of work. Then stop.
- Read only: `docs/STATUS.md`, `docs/BACKLOG.md`, and the files you will edit.
  Use `rg` to locate. Never `cat` a whole file you are not editing.
- Redirect all command output to `/tmp/x.log` and read the **last 30 lines** or a
  summary file. Never paste a full build log.
- No web searches. No fetching docs. If an API is unknown, read the vendored
  source in the repo or write the smallest possible probe test.
- No screenshots, no image uploads, no `Download workspace`.
- Final message: **10 lines maximum.** What changed, what was verified, what is
  next, what is blocked.

## 5. Honesty rules

- Never say a check passed unless you ran it in this session and saw the result.
  "Not run" is an acceptable and preferred answer.
- Never describe an internal semantic tree as platform accessibility.
- Never describe a passing compile as backend support.
- If you discover a previous claim was wrong, correct it in `docs/STATUS.md` and
  in the README claim it came from, in the same commit.

## 6. Loop protocol

```
read docs/STATUS.md and docs/BACKLOG.md
pick the first unchecked item that is not blocked
implement it (smallest diff that satisfies its acceptance criteria)
push
verify in CI (or state "not verified")
tick the box, update docs/STATUS.md (≤15 lines)
report ≤10 lines
```

If a CI run fails: fix only that failure, push, and stop. Do not bundle unrelated
changes into a red build.

## 7. Scope fences

- Do not start Android/iOS work before the desktop release gates are closed.
- Do not rewrite the software rasterizer for speed without a benchmark in the
  repo that shows the regression you are fixing.
- Do not add a dependency to `rih-core`, `rih-layout`, `rih-render` or
  `rih-text` without writing down, in `docs/STATUS.md`, why it cannot be avoided.
- `rih-core` stays no_std-friendly and dependency-free by policy. Treat that as a
  product requirement, not a preference.

## 8. Secrets

- `.github_token` is a credential. Never read, print, copy, commit or upload it.
- Never put a token in a file, a commit, a chat message or a command that echoes.
- If a push needs auth, use a transient askpass helper and delete it afterwards.
