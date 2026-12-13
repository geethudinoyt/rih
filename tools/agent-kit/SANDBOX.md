# Sandbox recovery — read this if git misbehaves

The arena sandbox is disposable. These are the failure modes seen so far and the
exact fix. Run the check **before** any work every session.

## Check first (5 seconds)

```bash
cd ~/rih
git rev-parse --abbrev-ref HEAD
git rev-parse HEAD
git rev-parse origin/main 2>/dev/null || echo "NO ORIGIN"
```

- `HEAD` must equal `origin/main` after a `git reset --hard origin/main`.
- If `NO ORIGIN` appears, the remote was lost — see below.
- If the two SHAs differ, **stop and fix**; do not edit files on a stale tree.

## Symptom: `fatal: 'origin' does not appear to be a git repository`

The sandbox loses `remote.origin` between sessions. Re-create it:

```bash
cd ~/rih
git remote remove origin 2>/dev/null
git remote add origin https://github.com/geethudinoyt/rih.git

cat > /tmp/askpass.sh <<'EOF'
#!/bin/sh
case "$1" in
  Username*) echo x-access-token ;;
  Password*) cat "$HOME/.github_token" ;;
esac
EOF
chmod +x /tmp/askpass.sh

GIT_ASKPASS=/tmp/askpass.sh GIT_TERMINAL_PROMPT=0 git fetch origin --prune
git rev-parse origin/main
```

## Token

- It lives at `~/.github_token`. It is already in the sandbox; use it, don't ask.
- **Never** `cat` it, echo it, commit it, or paste it into chat.
- Never embed it in a URL you display. Use the askpass helper above.
- If auth fails, report "auth failed" and stop. Do not retry in a loop.

## Symptom: `fatal: cannot prompt because user interactivity has been disabled`

Set `GIT_ASKPASS` and `GIT_TERMINAL_PROMPT=0` as shown above. That combination is
what makes the non-interactive sandbox authenticate.

## Symptom: Cargo / rustup missing

Expected. **Do not install a toolchain.** There is no build step in this sandbox.

```bash
export CARGO_TARGET_DIR=/tmp/rih-target   # only if cargo exists at all
```

Verification happens in GitHub Actions. Push, then read the run.

## Symptom: workspace over budget (128 MB / 10,000 files)

Something created build output inside the workspace. Find it, delete it, and never
do it again:

```bash
du -sh ./* 2>/dev/null | sort -rh | head
find . -name target -type d -prune
```

`.gitignore` does **not** protect the quota — only deleting does.

## Formatting you cannot check

There is no `cargo fmt` in the sandbox, so formatting failures land in CI and
waste a merge cycle. Obey these by hand:

- **No Rust line longer than 100 characters** (rustfmt's `max_width`).
- Trailing commas in multi-line `struct`/enum/match arms.
- `use` blocks sorted; one blank line between items.
- Before finishing: `awk 'length > 100 {print FILENAME":"FNR": "length}' $(git diff --name-only HEAD~1 | grep '\.rs$')`
  must print nothing.

## Definition of done — check every line before you report

```
[ ] git status is clean
[ ] HEAD is the commit you describe
[ ] no deleted file you did not intend to delete
[ ] no line > 100 chars
[ ] the doc named in the prompt exists in that commit
[ ] every fix has a test that would fail without it
```

If any box is unticked, say so in the report. A turn that says "done" while a
box is unticked is worse than a turn that says "incomplete", because it costs a
review cycle to discover.

## The one rule

If `git status` is not clean and `HEAD != origin/main` at the end of a turn,
the turn failed, regardless of what the report says.

## Run this first, every session

```bash
cd ~/rih && bash tools/agent-kit/sandbox-boot.sh
```

It restores the author identity, the missing origin remote and the askpass
helper, proves git fetch works, and reports leftover worktrees. Each of those
three broke separately during a single day, and each cost a turn that looked like
a code failure. One script, run first, removes the whole class.

Never leave a worktree behind after pushing: worktrees duplicate the tree, and
the workspace file quota is what killed the first long session.