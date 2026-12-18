#!/usr/bin/env bash
# Bring new upstream herdr commits into stockade.
#
# main does not share history with upstream: it was rewritten once (to change
# an author email), so a plain `git merge upstream/master` would see 1800
# unrelated commits. Instead, the last synced upstream commit is recorded in
# scripts/fork/upstream-base and the sync replays the fork on top of the new
# upstream:
#
#   1. old base + rename + skill   = what main would be without hand-made fork changes
#   2. main minus that              = the fork layer (README, workflows, fork-only
#                                     files and edits, scripts)
#   3. new upstream + rename + skill, then the fork layer cherry-picked on top
#
# Renamed lines never conflict, because step 3 regenerates them with
# apply-rename.sh. Only lines that both upstream and the fork changed by hand
# conflict, and then the script stops for a manual resolution.
#
# The result is one commit on top of main, on a new local branch
# sync/upstream-<sha>. main, upstream-mirror and the remote are not touched:
# test the branch, then integrate it (the script prints the commands).
#
# Usage:
#   scripts/fork/sync-upstream.sh [--no-fetch] [<upstream-ref>]   (default upstream/master)
#   scripts/fork/sync-upstream.sh --continue <worktree>           after resolving conflicts
#
# Environment (for tests):
#   SYNC_MAIN     fork branch to sync (default main)
#   SYNC_WORKDIR  where the temporary worktree goes (default: mktemp -d)
set -euo pipefail

FORK_MAIN="${SYNC_MAIN:-main}"
BASE_FILE="scripts/fork/upstream-base"

die() { printf 'sync-upstream: %s\n' "$*" >&2; exit 1; }
say() { printf 'sync-upstream: %s\n' "$*"; }

repo="$(git rev-parse --show-toplevel)"
cd "$repo"

fetch=1
continue_dir=""
ref=""
while [ $# -gt 0 ]; do
  case "$1" in
    --no-fetch) fetch=0 ;;
    --continue) continue_dir="${2:-}"; [ -n "$continue_dir" ] || die "--continue needs the worktree path"; shift ;;
    -h | --help) sed -n '2,/^set -euo/p' "$0" | sed '$d; s/^# \{0,1\}//'; exit 0 ;;
    -*) die "unknown option $1" ;;
    *) [ -z "$ref" ] || die "only one upstream ref"; ref="$1" ;;
  esac
  shift
done

# Commits made here are scaffolding (only the final one is kept), but git
# still wants an identity; the final commit uses the repository's own.
scaffold_commit() { # dir message -> prints commit id
  local dir="$1" msg="$2"
  git -C "$dir" add -A
  git -C "$dir" -c user.name=stockade-sync -c user.email=sync@localhost \
    commit -q --allow-empty --no-verify -m "$msg"
  git -C "$dir" rev-parse HEAD
}

# Run the fork's generators, from a fixed copy of main's scripts, in $1.
generate() { # dir
  local dir="$1"
  (cd "$dir" && "$scripts/apply-rename.sh" >/dev/null) ||
    die "apply-rename.sh failed in $dir (upstream changed an anchor?): fix scripts/fork/apply-rename.sh on $FORK_MAIN, remove the worktree (git worktree remove --force $dir), then rerun"
  (cd "$dir" && "$scripts/gen-skill.sh" >/dev/null) ||
    die "gen-skill.sh failed in $dir (upstream skill changed in a way the generator refuses): fix scripts/fork/gen-skill.sh on $FORK_MAIN, remove the worktree (git worktree remove --force $dir), then rerun"
}

finish() { # worktree base target
  local dir="$1" base="$2" target="$3" short tree commit branch list
  if [ -n "$(git -C "$dir" diff --name-only --diff-filter=U)" ]; then
    die "unresolved conflicts remain in $dir"
  fi
  printf '%s\n' "$target" > "$dir/$BASE_FILE"
  # The fork layer may carry generator changes; regenerate and verify.
  (cd "$dir" && scripts/fork/apply-rename.sh >/dev/null && scripts/fork/apply-rename.sh --check >/dev/null) ||
    die "rename is not clean after the sync; inspect $dir"
  (cd "$dir" && scripts/fork/gen-skill.sh >/dev/null && scripts/fork/gen-skill.sh --check >/dev/null) ||
    die "agent skill is not clean after the sync; inspect $dir"
  git -C "$dir" add -A
  tree="$(git -C "$dir" write-tree)"
  short="$(git rev-parse --short=8 "$target")"
  list="$(git log --reverse --format='- %h %s' "$base..$target")"
  commit="$(git commit-tree "$tree" -p "$FORK_MAIN" -m "chore(fork): sync with upstream herdr $short" -m "Upstream commits:
$list")"
  branch="sync/upstream-$short"
  git branch -f "$branch" "$commit"
  git worktree remove --force "$dir"
  say "created $branch ($(git rev-parse --short "$commit")) on top of $FORK_MAIN"
  echo
  echo "Upstream commits brought in:"
  echo "$list"
  echo
  echo "Files changed against $FORK_MAIN:"
  git diff --stat "$FORK_MAIN" "$branch" | tail -n 1
  echo
  echo "Next steps:"
  echo "  git switch $branch && just lint && just ci-tests 'all()'"
  echo "  git switch $FORK_MAIN && git merge --ff-only $branch"
  echo "  git branch -f upstream-mirror $(git rev-parse --short=8 "$target")"
  echo "  git push origin $FORK_MAIN upstream-mirror"
}

# --- continue after a manual resolution ----------------------------------------
if [ -n "$continue_dir" ]; then
  [ -f "$continue_dir/.sync-upstream" ] || die "$continue_dir is not a sync worktree"
  # shellcheck disable=SC1091
  . "$continue_dir/.sync-upstream"
  rm -f "$continue_dir/.sync-upstream"
  scripts="$continue_dir/scripts/fork"
  finish "$continue_dir" "$SYNC_BASE" "$SYNC_TARGET"
  exit 0
fi

# --- start a sync ---------------------------------------------------------------
[ "$fetch" = 0 ] || git fetch -q upstream
ref="${ref:-upstream/master}"
target="$(git rev-parse --verify "$ref^{commit}")" || die "unknown upstream ref $ref"
base="$(git show "$FORK_MAIN:$BASE_FILE" 2>/dev/null | tr -d '[:space:]')" ||
  die "$FORK_MAIN has no $BASE_FILE"
git rev-parse --verify -q "$base^{commit}" >/dev/null || die "base $base from $BASE_FILE is not in this repository (fetch upstream?)"

if [ "$base" = "$target" ]; then
  say "already up to date with $ref ($(git rev-parse --short=8 "$target"))"
  exit 0
fi
git merge-base --is-ancestor "$base" "$target" ||
  die "$ref does not descend from the recorded base $base (upstream rewrote history?)"
branch="sync/upstream-$(git rev-parse --short=8 "$target")"
if git rev-parse --verify -q "refs/heads/$branch" >/dev/null; then
  die "branch $branch already exists; delete it to sync again"
fi

work="${SYNC_WORKDIR:-$(mktemp -d)}"
dir="$work/sync-worktree"
scripts="$work/fork-scripts"
mkdir -p "$scripts"
# A fixed copy of main's scripts, so checkouts in the worktree cannot change them.
git archive "$FORK_MAIN" scripts/fork | tar -x -C "$scripts" --strip-components=2

say "base $(git rev-parse --short=8 "$base") -> $(git rev-parse --short=8 "$target") ($(git rev-list --count "$base..$target") upstream commits)"
git worktree add -q --detach "$dir" "$base"

# 1. old base + generators: the generated part of main.
generate "$dir"
renamed_base="$(scaffold_commit "$dir" "renamed upstream base")"
# 2. the fork layer: main's tree on top of that.
layer="$(git -c user.name=stockade-sync -c user.email=sync@localhost \
  commit-tree "$FORK_MAIN^{tree}" -p "$renamed_base" -m "fork layer")"
# 3. new upstream + generators, then the fork layer.
git -C "$dir" checkout -q --detach "$target"
generate "$dir"
scaffold_commit "$dir" "renamed upstream target" >/dev/null

if ! git -C "$dir" -c user.name=stockade-sync -c user.email=sync@localhost \
  cherry-pick --no-commit "$layer" >/dev/null 2>&1; then
  printf 'SYNC_BASE=%s\nSYNC_TARGET=%s\n' "$base" "$target" > "$dir/.sync-upstream"
  echo "sync-upstream: the fork layer conflicts with upstream in:" >&2
  git -C "$dir" diff --name-only --diff-filter=U | sed 's/^/  /' >&2
  echo "Resolve them in $dir (edit, then git add), and run:" >&2
  echo "  scripts/fork/sync-upstream.sh --continue $dir" >&2
  exit 2
fi

finish "$dir" "$base" "$target"
