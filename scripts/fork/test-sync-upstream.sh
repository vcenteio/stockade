#!/usr/bin/env bash
# Offline tests for scripts/fork/sync-upstream.sh. A toy upstream and a toy fork
# (with tiny stand-ins for apply-rename.sh and gen-skill.sh) live in a
# temporary directory; nothing touches the network or the real repository.
# Usage: scripts/fork/test-sync-upstream.sh
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
export GIT_AUTHOR_NAME=test GIT_AUTHOR_EMAIL=test@localhost
export GIT_COMMITTER_NAME=test GIT_COMMITTER_EMAIL=test@localhost

pass=0
fail() { echo "FAIL: $*" >&2; exit 1; }
ok() { pass=$((pass + 1)); echo "ok: $*"; }

up="$work/upstream"
fork="$work/fork"

# --- toy upstream -------------------------------------------------------------
git init -q -b master "$up"
mkdir -p "$up/skills/herdr"
printf 'run herdr\nline two\n' > "$up/app.txt"
printf 'a\n' > "$up/notes.txt"
printf 'use herdr\n' > "$up/skills/herdr/SKILL.md"
git -C "$up" add -A && git -C "$up" commit -q -m "feat: first"
c1="$(git -C "$up" rev-parse HEAD)"

# --- toy fork: clone, then the fork layer on main -----------------------------
git clone -q -o upstream "$up" "$fork"
git -C "$fork" switch -q -c main
mkdir -p "$fork/scripts/fork"
# Stand-in rename: herdr -> stockade in app.txt; refuses "ANCHOR-GONE".
cat > "$fork/scripts/fork/apply-rename.sh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
if grep -q ANCHOR-GONE app.txt; then echo "anchor not found" >&2; exit 1; fi
if [ "${1:-}" = --check ]; then ! grep -q herdr app.txt; exit; fi
sed -i 's/herdr/stockade/g' app.txt
EOF
# Stand-in skill generator.
cat > "$fork/scripts/fork/gen-skill.sh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
out="$(sed 's/herdr/stockade/g' skills/herdr/SKILL.md)"
if [ "${1:-}" = --check ]; then [ "$out" = "$(cat skills/stockade/SKILL.md)" ]; exit; fi
mkdir -p skills/stockade && printf '%s\n' "$out" > skills/stockade/SKILL.md
EOF
chmod +x "$fork/scripts/fork/"*.sh
cp "$here/sync-upstream.sh" "$fork/scripts/fork/sync-upstream.sh"
(cd "$fork" && scripts/fork/apply-rename.sh && scripts/fork/gen-skill.sh)
printf 'a-fork\n' > "$fork/notes.txt"           # hand-made fork edit
printf 'fork only\n' > "$fork/fork.txt"          # fork-only file
printf '%s\n' "$c1" > "$fork/scripts/fork/upstream-base"
git -C "$fork" add -A && git -C "$fork" commit -q -m "feat(fork): fork layer"
main_before="$(git -C "$fork" rev-parse main)"

# Upstream branches for each case, all on top of c1.
git -C "$up" switch -q -c clean "$c1"
printf 'run herdr now\nline two\n' > "$up/app.txt"     # changes a renamed line
printf 'new\n' > "$up/new.txt"
printf 'use herdr well\n' > "$up/skills/herdr/SKILL.md"
git -C "$up" add -A && git -C "$up" commit -q -m "fix: clean change"
c_clean="$(git -C "$up" rev-parse HEAD)"

git -C "$up" switch -q -c conflict "$c1"
printf 'a-upstream\n' > "$up/notes.txt"                # same line the fork edited
git -C "$up" add -A && git -C "$up" commit -q -m "fix: conflicting change"
c_conflict="$(git -C "$up" rev-parse HEAD)"

git -C "$up" switch -q -c broken "$c1"
printf 'ANCHOR-GONE herdr\n' > "$up/app.txt"
git -C "$up" add -A && git -C "$up" commit -q -m "refactor: drop the anchor"

sync() { (cd "$fork" && SYNC_WORKDIR="$work/run-$1" scripts/fork/sync-upstream.sh "${@:2}") >"$work/out" 2>&1; }
show() { git -C "$fork" show "$1" 2>/dev/null; }

# 1. Nothing to do when the ref is the recorded base.
git -C "$fork" fetch -q upstream
sync uptodate --no-fetch "$c1" || fail "up-to-date run failed: $(cat "$work/out")"
grep -q "already up to date" "$work/out" || fail "expected 'already up to date': $(cat "$work/out")"
ok "up to date"

# 2. A clean sync: renamed lines follow upstream, the fork layer is kept.
sync clean upstream/clean || fail "clean sync failed: $(cat "$work/out")"
b="sync/upstream-$(git -C "$fork" rev-parse --short=8 "$c_clean")"
[ "$(show "$b:app.txt")" = "$(printf 'run stockade now\nline two')" ] || fail "renamed line: $(show "$b:app.txt")"
[ "$(show "$b:notes.txt")" = "a-fork" ] || fail "fork edit lost: $(show "$b:notes.txt")"
[ "$(show "$b:fork.txt")" = "fork only" ] || fail "fork-only file lost"
[ "$(show "$b:new.txt")" = "new" ] || fail "upstream file missing"
[ "$(show "$b:skills/stockade/SKILL.md")" = "use stockade well" ] || fail "skill not regenerated"
[ "$(show "$b:scripts/fork/upstream-base")" = "$c_clean" ] || fail "upstream-base not updated"
[ "$(git -C "$fork" rev-parse "$b^")" = "$main_before" ] || fail "sync commit is not on top of main"
[ "$(git -C "$fork" rev-parse main)" = "$main_before" ] || fail "main moved"
git -C "$fork" log -1 --format=%B "$b" | grep -q "^chore(fork): sync with upstream herdr" || fail "commit subject"
git -C "$fork" log -1 --format=%B "$b" | grep -q "fix: clean change" || fail "commit body lacks upstream commits"
[ ! -e "$work/run-clean/sync-worktree" ] || fail "worktree left behind"
ok "clean sync"

sync again upstream/clean && fail "a second sync to the same commit should refuse"
grep -q "already exists" "$work/out" || fail "expected 'already exists': $(cat "$work/out")"
ok "refuses an existing sync branch"

# 3. A conflict stops, keeps the worktree, and --continue finishes.
set +e; sync conflict upstream/conflict; rc=$?; set -e
[ "$rc" = 2 ] || fail "conflict should exit 2, got $rc: $(cat "$work/out")"
grep -q "notes.txt" "$work/out" || fail "conflict report lacks notes.txt: $(cat "$work/out")"
wt="$work/run-conflict/sync-worktree"
[ -d "$wt" ] || fail "conflict worktree missing"
printf 'a-fork-and-upstream\n' > "$wt/notes.txt"
git -C "$wt" add notes.txt
(cd "$fork" && scripts/fork/sync-upstream.sh --continue "$wt") >"$work/out" 2>&1 || fail "--continue failed: $(cat "$work/out")"
b="sync/upstream-$(git -C "$fork" rev-parse --short=8 "$c_conflict")"
[ "$(show "$b:notes.txt")" = "a-fork-and-upstream" ] || fail "resolution lost"
[ "$(show "$b:scripts/fork/upstream-base")" = "$c_conflict" ] || fail "upstream-base after --continue"
[ -z "$(show "$b:.sync-upstream")" ] || fail "state file committed"
ok "conflict and --continue"

# 4. A generator failure stops with a pointer to the script.
set +e; sync broken upstream/broken; rc=$?; set -e
[ "$rc" = 1 ] || fail "broken anchor should exit 1, got $rc"
grep -q "apply-rename.sh failed" "$work/out" || fail "expected rename failure: $(cat "$work/out")"
ok "generator failure"

echo "passed $pass"
