#!/usr/bin/env bash
# Remove a directory created by prepare.sh, along with its git worktree and ref.
#
# Usage: cleanup.sh <dir printed by prepare.sh>
set -euo pipefail

dir="${1:?usage: cleanup.sh <dir>}"
marker="$dir/.review-pr"

# The marker is what makes the rm -rf below safe.
[ -f "$marker" ] || { echo "error: $dir was not created by prepare.sh" >&2; exit 1; }

source_repo="$(sed -n 1p "$marker")"
tmp_ref="$(sed -n 2p "$marker")"

# Commands run during the review may have started a file watcher in the checkout.
git -C "$dir/repo" fsmonitor--daemon stop >/dev/null 2>&1 || true

if [ -n "$source_repo" ]; then
  git --git-dir="$source_repo" worktree remove --force "$dir/repo" 2>/dev/null || true
fi
# Some package managers write read-only caches.
chmod -R u+w "$dir" 2>/dev/null || true
rm -rf "$dir"
if [ -n "$source_repo" ]; then
  git --git-dir="$source_repo" worktree prune
  git --git-dir="$source_repo" update-ref -d "$tmp_ref" 2>/dev/null || true
fi
echo "removed $dir"
