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

## The one rule

If `git status` is not clean and `HEAD != origin/main` at the end of a turn,
the turn failed, regardless of what the report says.
