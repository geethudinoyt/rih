#!/usr/bin/env bash
# rih.sh - guardrails for working on RIH from a disposable sandbox.
#
#   ./rih.sh new [dir]      clone (or fast-forward) the repo, apply ignore guards
#   ./rih.sh status         where am I, is the tree clean, what is next
#   ./rih.sh budget         workspace file count / size vs the hard limits
#   ./rih.sh sync "msg"     commit everything, push, verify origin == HEAD
#   ./rih.sh gate [crate]   fmt + clippy + test (+ wasm) -> /tmp/rih-gate.txt
#
# Linux/macOS only. On Windows use scripts\setup-windows.ps1 and then run these
# commands inside WSL, or install Git Bash.
set -uo pipefail

REPO="${RIH_REPO:-https://github.com/geethudinoyt/rih.git}"
DIR="${RIH_DIR:-$HOME/rih}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-/tmp/rih-target}"
RUST_BACKTRACE="${RUST_BACKTRACE:-1}"
export RUST_BACKTRACE
export CARGO_TERM_COLOR=never
export CARGO_NET_RETRY=5

MAX_FILES=8000
MAX_MB=60

red()  { printf '\033[31m%s\033[0m\n' "$*"; }
grn()  { printf '\033[32m%s\033[0m\n' "$*"; }
ylw()  { printf '\033[33m%s\033[0m\n' "$*"; }

count_files() { find . -path ./.git -prune -o -path ./target -prune -o -type f -print | wc -l | tr -d ' '; }
size_mb()     { du -sm --exclude=.git --exclude=target . 2>/dev/null | cut -f1 || du -sm . | cut -f1; }

cmd_budget() {
  local f m
  f=$(count_files); m=$(size_mb)
  printf 'files: %s / %s\nsize:  %s MB / %s MB\n' "$f" "$MAX_FILES" "$m" "$MAX_MB"
  if [ "$f" -gt "$MAX_FILES" ] || [ "$m" -gt "$MAX_MB" ]; then
    red "OVER BUDGET: the chat workspace drops files silently past 128 MB / 10k."
    echo "biggest directories:"
    du -sm ./* 2>/dev/null | sort -rn | head -5
    return 1
  fi
  grn "within budget"
}

cmd_new() {
  local dest="${1:-$DIR}"
  if [ -d "$dest/.git" ]; then
    git -C "$dest" fetch --prune origin
    git -C "$dest" checkout main
    git -C "$dest" pull --ff-only
  else
    git clone "$REPO" "$dest"
  fi
  cd "$dest" || exit 1

  # ignore guards, idempotent
  local want='/target
**/target
*.rlib
*.log
.gate-result.*
.DS_Store
*.pdb
.env
.env.*
.github_token'
  touch .gitignore
  while IFS= read -r line; do
    grep -qxF -- "$line" .gitignore || printf '%s\n' "$line" >> .gitignore
  done <<< "$want"

  grn "ready: $dest"
  git log -2 --oneline
  [ -f docs/STATUS.md ] && { echo; cat docs/STATUS.md; } || ylw "no docs/STATUS.md yet -> create it from the template"
}

cmd_status() {
  echo "== branch"; git branch --show-current
  echo "== head";   git log -2 --oneline
  echo "== tree";   [ -z "$(git status --porcelain)" ] && grn "clean" || git status --short
  echo "== ahead";  git rev-list --count origin/main..HEAD 2>/dev/null || echo "?"
  echo
  [ -f docs/STATUS.md ] && cat docs/STATUS.md || ylw "no docs/STATUS.md"
}

cmd_sync() {
  local msg="${1:-}"
  [ -z "$msg" ] && { red "usage: rih.sh sync \"message\""; return 2; }

  git add -A
  local staged
  staged=$(git diff --cached --name-only)
  [ -z "$staged" ] && { ylw "nothing to commit"; return 0; }

  # hard refusals
  if printf '%s\n' "$staged" | grep -Eq '(^|/)(target/|node_modules/)|\.github_token$|\.env(\.|$)'; then
    red "REFUSING: build output or a secret is staged:"; printf '%s\n' "$staged" | grep -E 'target/|node_modules/|token|\.env'
    git reset >/dev/null; return 1
  fi
  if printf '%s\n' "$staged" | grep -Eq '(\.rlib|\.pdb|\.exe|\.dll|\.dylib|\.so)$'; then
    red "REFUSING: binary build output is staged"; git reset >/dev/null; return 1
  fi
  if git diff --cached -U0 | grep -Eq '(ghp_|github_pat_|AKIA[0-9A-Z]{16})'; then
    red "REFUSING: a token-like string is in the diff"; git reset >/dev/null; return 1
  fi

  git commit -q -m "$msg" || return $?

  for i in 1 2 3; do
    if git push -q origin HEAD; then break; fi
    ylw "push failed (attempt $i), backing off ${i}0s"
    sleep "$((i*10))"   # rate-limited remotes usually clear in seconds
  done

  local local_sha remote_sha
  local_sha=$(git rev-parse HEAD)
  remote_sha=$(git ls-remote origin refs/heads/"$(git branch --show-current)" | cut -f1)
  if [ "$local_sha" = "$remote_sha" ]; then
    grn "pushed: $local_sha"
  else
    red "NOT PUSHED: local $local_sha != remote $remote_sha"
    return 1
  fi
}

run_step() {
  local name="$1"; shift
  local log="/tmp/rih-$name.log" t0=$SECONDS
  if "$@" >"$log" 2>&1; then
    printf 'PASS %-28s %3ss\n' "$name" "$((SECONDS-t0))"
    return 0
  fi
  printf 'FAIL %-28s %3ss\n' "$name" "$((SECONDS-t0))"
  echo "---- last 25 lines of $log ----"
  tail -25 "$log"
  echo "-------------------------------"
  return 1
}

cmd_gate() {
  local crate="${1:-}"
  local pkg=(); [ -n "$crate" ] && pkg=(-p "$crate")
  local out=/tmp/rih-gate.txt; : >"$out"
  local fail=0

  run_step fmt cargo fmt --all -- --check || fail=1
  run_step clippy cargo clippy --workspace --all-targets -- -D warnings || fail=1
  if [ -n "$crate" ]; then
    run_step "test:$crate" cargo test "${pkg[@]}" || fail=1
  else
    run_step test cargo test --workspace || fail=1
  fi  run_step wasm-check cargo check -p rih-web --target wasm32-unknown-unknown || fail=1
  run_step wasm-clippy cargo clippy -p rih-web --target wasm32-unknown-unknown --all-targets -- -D warnings || fail=1
  run_step studio-bench cargo bench -p rih-render --no-run || fail=1

  if [ "$fail" -eq 0 ]; then
    grn "GATE GREEN" | tee -a "$out"
    return 0
  fi
  red "GATE RED (details in /tmp/rih-gate.txt)" | tee -a "$out"
  return 1
}

case "${1:-}" in
  new)    shift; cmd_new "$@" ;;
  status) cmd_status ;;
  budget) cmd_budget ;;
  sync)   shift; cmd_sync "$@" ;;
  gate)   shift; cmd_gate "$@" ;;
  *) sed -n '2,12p' "$0"; exit 1 ;;
esac
