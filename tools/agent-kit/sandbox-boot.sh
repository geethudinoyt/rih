#!/usr/bin/env bash
# sandbox-boot.sh - rebuild the arena sandbox's git state after a reset.
#
#   bash tools/agent-kit/sandbox-boot.sh [repo-dir]
#
# The sandbox is disposable: over one day it lost its git remote, its author
# identity, and its credential helper, each at a different reset. Every failure
# looked like a code problem and cost a turn. This script restores all three and
# proves the fetch works, in one idempotent command.
#
# It prints no secrets and needs none: the token is read by the askpass helper,
# never by this script.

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

cat > /tmp/rh-askpass.sh <<'ASKPASS'
#!/bin/sh
case "$1" in
    Username*) echo x-access-token ;;
    Password*) cat "$HOME/.github_token" ;;
esac
ASKPASS
chmod +x /tmp/rh-askpass.sh

export GIT_ASKPASS=/tmp/rh-askpass.sh
export GIT_TERMINAL_PROMPT=0

if [ ! -f "$HOME/.github_token" ]; then
    echo "sandbox-boot: WARNING ~/.github_token is missing; pushes will fail" >&2
fi

if GIT_ASKPASS=/tmp/rh-askpass.sh GIT_TERMINAL_PROMPT=0 \
        git fetch origin --prune >/dev/null 2>&1; then
    echo "sandbox-boot: fetch ok"
else
    echo "sandbox-boot: fetch FAILED - auth or network" >&2
fi

# Worktrees multiply the workspace file count, which is the quota that already
# killed one session. Drop the ones left behind by finished turns.
git worktree prune
for path in $(git worktree list --porcelain | awk '/^worktree /{print $2}'); do
    case "$path" in
        "$REPO") ;;
        *) echo "sandbox-boot: leftover worktree $path (remove with: git worktree remove --force $path)" ;;
    esac
done

echo "sandbox-boot: HEAD $(git rev-parse --short HEAD 2>/dev/null || echo none)" \
     "origin/main $(git rev-parse --short origin/main 2>/dev/null || echo none)"
