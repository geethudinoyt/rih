#!/usr/bin/env bash
# sandbox-boot.sh - rebuild the arena sandbox's git state after a reset.
#
#   bash tools/agent-kit/sandbox-boot.sh [repo-dir]
#
# The sandbox is disposable. In one day it lost, at different resets:
#   1. remote.origin   -> git fetch silently did nothing
#   2. user.name/email -> commits refused
#   3. the askpass helper -> "authentication prevented git fetch"
#
# Cause of (3), which is the subtle one: every agent turn runs in a FRESH SHELL.
# `export GIT_ASKPASS=...` dies with the shell that set it, and a helper written
# to /tmp can be cleaned between turns. So the helper is installed in $HOME and
# registered in git config, which persists in .git/config and needs no exports.
#
# Prints no secrets; the token is read by the helper, never by this script.

set -u

REPO="${1:-$HOME/rih}"
if [ ! -d "$REPO/.git" ]; then
    echo "sandbox-boot: no git repo at $REPO" >&2
    exit 1
fi
cd "$REPO" || exit 1

git config user.name "${RIH_GIT_NAME:-geethudinoyt}"
git config user.email "${RIH_GIT_EMAIL:-pgboyahpgr@gmail.com}"

if ! git remote get-url origin >/dev/null 2>&1; then
    git remote add origin https://github.com/geethudinoyt/rih.git
    echo "sandbox-boot: restored missing remote origin"
fi

HELPER="$HOME/.rih-askpass.sh"
cat > "$HELPER" <<'ASKPASS'
#!/bin/sh
case "$1" in
    Username*) echo x-access-token ;;
    Password*) cat "$HOME/.github_token" ;;
esac
ASKPASS
chmod +x "$HELPER"

# Persisted in git config, so it applies to every later shell and every plain
# `git fetch` / `git push` without any environment variable.
git config --global core.askpass "$HELPER"
git config --global credential.helper ""
export GIT_TERMINAL_PROMPT=0

if [ ! -f "$HOME/.github_token" ]; then
    echo "sandbox-boot: WARNING ~/.github_token is missing; pushes will fail" >&2
fi

if git fetch origin --prune >/dev/null 2>&1; then
    echo "sandbox-boot: fetch ok"
else
    echo "sandbox-boot: fetch FAILED - token or network" >&2
    echo "sandbox-boot: askpass=$HELPER token=$([ -f "$HOME/.github_token" ] && echo present || echo missing)" >&2
fi

# Worktrees duplicate the tree and the workspace file quota already killed one
# session. Report leftovers; remove them with git worktree remove --force.
git worktree prune
for path in $(git worktree list --porcelain | awk '/^worktree /{print $2}'); do
    case "$path" in
        "$REPO") ;;
        *) echo "sandbox-boot: leftover worktree $path" ;;
    esac
done

echo "sandbox-boot: HEAD $(git rev-parse --short HEAD 2>/dev/null || echo none)" \
     "origin/main $(git rev-parse --short origin/main 2>/dev/null || echo none)"
