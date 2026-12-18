#!/usr/bin/env bash
# Offline tests for scripts/fork/gen-skill.sh. Each case runs the generator in
# a throwaway git repository holding a copy of the upstream skill, so the real
# tree is never touched.
# Usage: scripts/fork/test-gen-skill.sh
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "$here/../.." && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

pass=0
fail=0

# setup: fresh repo with the real upstream skill and the generator.
setup() {
  rm -rf "$work/repo"
  mkdir -p "$work/repo/skills/herdr" "$work/repo/scripts/fork"
  cp "$root/skills/herdr/SKILL.md" "$work/repo/skills/herdr/SKILL.md"
  cp "$here/gen-skill.sh" "$work/repo/scripts/fork/gen-skill.sh"
  git -C "$work/repo" init -q
}

gen() { (cd "$work/repo" && scripts/fork/gen-skill.sh "$@") >"$work/out" 2>&1; }

expect_ok() {
  local name="$1"; shift
  if gen "$@"; then pass=$((pass + 1)); echo "ok: $name"
  else fail=$((fail + 1)); echo "FAIL: $name (expected success)"; cat "$work/out"; fi
}

expect_error() {
  local name="$1" message="$2"; shift 2
  if gen "$@"; then
    fail=$((fail + 1)); echo "FAIL: $name (expected an error)"
  elif ! grep -qF -- "$message" "$work/out"; then
    fail=$((fail + 1)); echo "FAIL: $name (wrong error)"; cat "$work/out"
  else
    pass=$((pass + 1)); echo "ok: $name"
  fi
}

upstream="$work/repo/skills/herdr/SKILL.md"
generated="$work/repo/skills/stockade/SKILL.md"

# 1. Generates, and the output is what the repository has committed.
setup
expect_ok "generates from the upstream skill"
if cmp -s "$generated" "$root/skills/stockade/SKILL.md"; then
  pass=$((pass + 1)); echo "ok: output matches the committed skill"
else
  fail=$((fail + 1)); echo "FAIL: output differs from skills/stockade/SKILL.md"
fi
if grep -q '^name: stockade$' "$generated" && grep -q 'test "${STOCKADE_ENV:-}" = 1' "$generated"; then
  pass=$((pass + 1)); echo "ok: renamed name and environment check"
else
  fail=$((fail + 1)); echo "FAIL: name or STOCKADE_ENV check missing"
fi
expect_ok "check passes right after generating" --check

# 2. --check notices a stale skill and does not rewrite it.
printf '\nUpstream added a line.\n' >> "$upstream"
expect_error "check fails when upstream changed" "is out of date" --check
if grep -q "Upstream added a line" "$generated"; then
  fail=$((fail + 1)); echo "FAIL: --check rewrote the skill"
else
  pass=$((pass + 1)); echo "ok: --check left the skill alone"
fi
expect_ok "regenerates after the upstream change"

# 3. Guards against wording a plain rename would get wrong.
setup
printf '\nSet `HERDR_CONFIG_PATH` first.\n' >> "$upstream"
expect_error "unknown HERDR_ variable" "HERDR_CONFIG_PATH is not renamed"

setup
printf '\nSee https://herdr.dev/docs.\n' >> "$upstream"
expect_error "link to the upstream website" "links to the upstream website"

setup
printf '\nRun `npx skills add herdrdev/herdr`.\n' >> "$upstream"
expect_error "upstream install command" "upstream GitHub organization"

setup
printf '\nLogs live in ~/.config/herdr/logs.\n' >> "$upstream"
expect_error "herdr-prefixed path" "herdr-prefixed identifier"

# 4. Anchors for the fork notes.
setup
sed -i 's/^To control a saved SSH machine,/To drive a saved SSH machine,/' "$upstream"
expect_error "missing remote anchor" "anchor must occur exactly once"

setup
sed -i 's/^name: herdr$/name: herdr\nlicense: Apache-2.0/' "$upstream"
expect_error "unexpected frontmatter" "frontmatter is not"

echo "passed $pass, failed $fail"
[ "$fail" -eq 0 ]
