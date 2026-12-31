#!/usr/bin/env bash
# Resolve a pull request and check it out in an isolated directory.
#
# Usage: prepare.sh <pr-url | number | #number>
#
# Never touches the caller's branch, index or working tree. Undo with cleanup.sh.
set -euo pipefail

die() { echo "error: $*" >&2; exit 1; }
trap 'echo "error: prepare.sh line $LINENO failed: $BASH_COMMAND" >&2' ERR

[ $# -eq 1 ] && [ -n "$1" ] || die "usage: prepare.sh <pr-url | number>"
command -v gh >/dev/null || die "the GitHub CLI (gh) is required: https://cli.github.com"
command -v git >/dev/null || die "git is required"

# Accept "#123", and URLs copied from sub-pages such as /pull/123/files#diff-abc.
ref="${1#\#}"
case "$ref" in
  http://*|https://*)
    ref="$(printf '%s' "$ref" | sed -E 's#(/pull/[0-9]+).*$#\1#')"
    printf '%s' "$ref" | grep -Eq '^https?://[^/]+/[^/]+/[^/]+/pull/[0-9]+$' || die "not a pull request URL: $1"
    ;;
  *)
    printf '%s' "$ref" | grep -Eq '^[0-9]+$' || die "expected a pull request URL or number, got: $1"
    git rev-parse --git-dir >/dev/null 2>&1 || die "a bare PR number only works inside a clone of its repository; pass the full URL instead"
    ;;
esac

# gh decides which repo a bare number belongs to; read the answer back from the URL.
url="$(gh pr view "$ref" --json url --jq .url)" || die "could not load pull request $1"
number="${url##*/}"
slug="$(printf '%s' "$url" | sed -E 's#^https?://[^/]+/([^/]+/[^/]+)/pull/.*$#\1#')"
host="$(printf '%s' "$url" | sed -E 's#^https?://([^/]+)/.*$#\1#')"

tmp="${TMPDIR:-/tmp}"
dir="$(mktemp -d "${tmp%/}/review-pr.XXXXXX")"
repo="$dir/repo"
touch "$dir/.review-pr"
trap 'code=$?; [ $code -eq 0 ] || { "$(dirname "$0")/cleanup.sh" "$dir" >/dev/null 2>&1 || true; }' EXIT

gh pr view "$url" --json number,title,body,url,state,isDraft,author,baseRefName,baseRefOid,headRefName,headRefOid,additions,deletions,changedFiles,labels,commits,closingIssuesReferences,statusCheckRollup,reviews,comments > "$dir/pr.json"
gh api --hostname "$host" --paginate "repos/$slug/pulls/$number/comments" \
  --jq '.[] | {path, line, side, user: .user.login, body, in_reply_to_id}' > "$dir/review-comments.jsonl"
association="$(gh api --hostname "$host" "repos/$slug/pulls/$number" --jq .author_association)"
me="$(gh api --hostname "$host" user --jq .login 2>/dev/null || true)"
IFS=$'\t' read -r author base head state <<TSV
$(gh pr view "$url" --json author,baseRefOid,headRefOid,state,isDraft --jq '[.author.login, .baseRefOid, .headRefOid, .state + (if .isDraft then " (draft)" else "" end)] | @tsv')
TSV

# Applies to every git command below, including those gh runs.
# - Hooks off: a relative core.hooksPath (husky and friends) resolves inside the new
#   checkout, which would run the PR's own scripts.
# - fsmonitor off: it would start a watcher daemon that outlives the checkout.
export GIT_CONFIG_COUNT=2
export GIT_CONFIG_KEY_0=core.hooksPath GIT_CONFIG_VALUE_0=/dev/null
export GIT_CONFIG_KEY_1=core.fsmonitor GIT_CONFIG_VALUE_1=false
export GIT_LFS_SKIP_SMUDGE=1 GIT_TERMINAL_PROMPT=0

# Reuse the local clone when it is the right repository; otherwise make a throwaway one.
source_repo=""
remote=""
if git rev-parse --git-dir >/dev/null 2>&1; then
  remote="$(git remote -v | awk -v want="$slug" '
    { u = tolower($2); sub(/\/$/, "", u); sub(/\.git$/, "", u); w = tolower(want)
      n = length(u) - length(w)
      if (n > 0 && substr(u, n + 1) == w && substr(u, n, 1) ~ /[:\/]/) { print $1; exit } }')"
  [ -z "$remote" ] || source_repo="$(cd "$(git rev-parse --git-common-dir)" && pwd)"
fi

if [ -n "$source_repo" ]; then
  tmp_ref="refs/review-pr/$(basename "$dir")"
  printf '%s\n%s\n' "$source_repo" "$tmp_ref" > "$dir/.review-pr"
  git fetch --quiet --no-tags "$remote" "+refs/pull/$number/head:$tmp_ref"
  git worktree add --quiet --detach "$repo" "$head"
else
  remote=origin
  gh repo clone "$host/$slug" "$repo" -- --quiet --no-checkout --filter=blob:none
  git -C "$repo" fetch --quiet --no-tags origin "refs/pull/$number/head"
  git -C "$repo" checkout --quiet --detach "$head"
fi

# Diff against where the branch forked, not the tip of the base branch, so unrelated
# commits on the base don't show up as changes. The API covers shallow clones.
git -C "$repo" cat-file -e "$base^{commit}" 2>/dev/null || git -C "$repo" fetch --quiet --no-tags "$remote" "$base"
merge_base="$(git -C "$repo" merge-base "$base" "$head" 2>/dev/null || true)"
if [ -z "$merge_base" ]; then
  merge_base="$(gh api --hostname "$host" "repos/$slug/compare/$base...$head" --jq .merge_base_commit.sha)"
  git -C "$repo" fetch --quiet --no-tags "$remote" "$merge_base"
fi
git -C "$repo" diff "$merge_base" "$head" > "$dir/diff.patch"

trusted=no
case "$association" in OWNER|MEMBER|COLLABORATOR) trusted=yes ;; esac
[ -z "$me" ] || [ "$me" != "$author" ] || trusted=yes

cat <<OUT
pr:           $url
repo:         $slug
number:       $number
state:        $state
author:       $author ($association)
trusted:      $trusted
merge_base:   $merge_base
head:         $head
dir:          $dir
checkout:     $repo
diff:         $dir/diff.patch
metadata:     $dir/pr.json
comments:     $dir/review-comments.jsonl

OUT
# Large PRs would flood the reader; the full list is one command away.
git -C "$repo" diff --stat=120 --stat-count=40 "$merge_base" "$head"
