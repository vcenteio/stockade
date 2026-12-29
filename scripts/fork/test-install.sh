#!/usr/bin/env bash
# Offline tests for scripts/fork/install.sh. A fake `gh` serves a local archive,
# so nothing touches the network or the real install directory.
# Usage: scripts/fork/test-install.sh
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
installer="$here/install.sh"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

arch="$(uname -m)"
case "$arch" in
  x86_64 | amd64) arch=x86_64 ;;
  aarch64 | arm64) arch=aarch64 ;;
  *) echo "skip: unsupported test host architecture $arch"; exit 0 ;;
esac
asset="stockade-linux-${arch}.tar.gz"

# A fake release: a tiny "stockade" script packed like the real archive.
mkdir -p "$work/release/pkg" "$work/bin"
printf '#!/bin/sh\necho "stockade 0.0.0-test"\n' > "$work/release/pkg/stockade"
chmod +x "$work/release/pkg/stockade"
mkdir -p "$work/release/pkg/skills/stockade" "$work/release/pkg/skills/stockade-steps"
printf -- '---\nname: stockade-steps\n---\nsteps skill\n' > "$work/release/pkg/skills/stockade-steps/SKILL.md"
printf -- '---\nname: stockade\n---\ntest skill\n' > "$work/release/pkg/skills/stockade/SKILL.md"
tar -C "$work/release/pkg" -czf "$work/release/$asset" stockade skills/stockade/SKILL.md skills/stockade-steps/SKILL.md
(cd "$work/release" && sha256sum "$asset" > sha256sums.txt)

# Fake gh: `auth status` succeeds; `release download ... -D dir` copies the fake release.
cat > "$work/bin/gh" <<EOF
#!/bin/sh
if [ "\$1" = auth ]; then exit 0; fi
dir=""
while [ \$# -gt 0 ]; do
  if [ "\$1" = "-D" ]; then dir="\$2"; fi
  shift
done
cp "$work/release/$asset" "$work/release/sha256sums.txt" "\$dir/"
EOF
chmod +x "$work/bin/gh"

pass=0
fail() { echo "FAIL: $*" >&2; exit 1; }
# HOME points into $work so the default skill directories never touch the real ones.
mkdir -p "$work/home"
run_installer() { HOME="$work/home" PATH="$work/bin:$PATH" STOCKADE_INSTALL_DIR="$1" sh "$installer" "${@:2}"; }

# 1. A matching checksum installs an executable binary.
out="$(run_installer "$work/ok" 2>&1)" || fail "valid release should install: $out"
[ -x "$work/ok/stockade" ] || fail "binary missing after a valid install"
echo "$out" | grep -q "stockade 0.0.0-test" || fail "installed binary did not run: $out"
grep -q "test skill" "$work/home/.claude/skills/stockade/SKILL.md" || fail "skill not installed in ~/.claude/skills: $out"
grep -q "steps skill" "$work/home/.claude/skills/stockade-steps/SKILL.md" || fail "steps skill not installed: $out"
echo "$out" | grep -q "When a project has a STEPS.md" || fail "no advice about STEPS.md: $out"
[ ! -e "$work/home/.agents" ] || fail "created ~/.agents although it did not exist"
pass=$((pass + 1))

# 1b. ~/.agents/skills gets the skill too when ~/.agents exists.
# The advice about STEPS.md stops once the global instructions name the skill.
mkdir -p "$work/home/.agents"
echo "report them with the stockade-steps skill" > "$work/home/.claude/CLAUDE.md"
out="$(run_installer "$work/ok" 2>&1)" || fail "reinstall should succeed: $out"
grep -q "test skill" "$work/home/.agents/skills/stockade/SKILL.md" || fail "skill not installed in ~/.agents/skills: $out"
echo "$out" | grep -q "When a project has a STEPS.md" && fail "repeated the advice about STEPS.md: $out"
pass=$((pass + 1))

# 1c. STOCKADE_SKILL_DIRS picks the directories; empty skips the skill.
out="$(STOCKADE_SKILL_DIRS="$work/s1:$work/s2" run_installer "$work/dirs" 2>&1)" || fail "custom skill dirs: $out"
[ -f "$work/s1/stockade/SKILL.md" ] && [ -f "$work/s2/stockade/SKILL.md" ] || fail "skill missing in custom dirs: $out"
rm -rf "$work/home/.claude"
out="$(STOCKADE_SKILL_DIRS= run_installer "$work/noskill" 2>&1)" || fail "empty skill dirs: $out"
[ -x "$work/noskill/stockade" ] || fail "binary missing when skipping the skill"
[ ! -e "$work/home/.claude" ] || fail "empty STOCKADE_SKILL_DIRS still installed the skill"
pass=$((pass + 1))

# 1c2. A release with only the first skill (such as v0.9.5-stockade.6) installs that one.
tar -C "$work/release/pkg" -czf "$work/release/$asset" stockade skills/stockade/SKILL.md
(cd "$work/release" && sha256sum "$asset" > sha256sums.txt)
out="$(STOCKADE_SKILL_DIRS="$work/s3" run_installer "$work/one-skill" 2>&1)" || fail "release with one skill: $out"
[ -f "$work/s3/stockade/SKILL.md" ] && [ ! -e "$work/s3/stockade-steps" ] || fail "wrong skills from a one-skill release: $out"
echo "$out" | grep -q "When a project has a STEPS.md" && fail "advice without the steps skill: $out"
pass=$((pass + 1))

# 1d. A release without the skill (such as v0.9.5-stockade.1) installs only the binary.
tar -C "$work/release/pkg" -czf "$work/release/$asset" stockade
(cd "$work/release" && sha256sum "$asset" > sha256sums.txt)
out="$(run_installer "$work/old" 2>&1)" || fail "release without a skill should install: $out"
[ -x "$work/old/stockade" ] || fail "binary missing for a release without a skill"
echo "$out" | grep -q "has no agent skill" || fail "expected a no-skill note: $out"
[ ! -e "$work/home/.claude" ] || fail "release without a skill created a skill directory"
pass=$((pass + 1))

# 1e. Without a logged-in gh, or when gh fails, curl downloads the release.
cat > "$work/bin/curl" <<EOF
#!/bin/sh
while [ \$# -gt 0 ]; do
  case "\$1" in
    -o) out="\$2"; shift ;;
    https://*) url="\$1" ;;
  esac
  shift
done
echo "\$url" >> "$work/curl.log"
cp "$work/release/\${url##*/}" "\$out"
EOF
chmod +x "$work/bin/curl"
cp "$work/bin/gh" "$work/gh.ok"
printf '#!/bin/sh\nexit 1\n' > "$work/bin/gh"
out="$(run_installer "$work/curl-only" v1.2.3 2>&1)" || fail "install without gh should succeed: $out"
[ -x "$work/curl-only/stockade" ] || fail "binary missing after a curl install"
grep -q "/releases/download/v1.2.3/$asset" "$work/curl.log" || fail "unexpected curl URL: $(cat "$work/curl.log")"
printf '#!/bin/sh\n[ "$1" = auth ]\n' > "$work/bin/gh"
out="$(run_installer "$work/gh-fails" 2>&1)" || fail "install should fall back to curl: $out"
[ -x "$work/gh-fails/stockade" ] || fail "binary missing after falling back to curl"
grep -q "/releases/latest/download/$asset" "$work/curl.log" || fail "unexpected curl URL: $(cat "$work/curl.log")"
cp "$work/gh.ok" "$work/bin/gh"
pass=$((pass + 1))

# 2. A tampered archive is rejected and nothing is installed.
printf 'tampered' >> "$work/release/$asset"
if out="$(run_installer "$work/bad" 2>&1)"; then fail "tampered archive was accepted"; fi
echo "$out" | grep -q "checksum mismatch" || fail "expected a checksum mismatch message: $out"
[ ! -e "$work/bad/stockade" ] || fail "tampered archive left a binary behind"
pass=$((pass + 1))

# 3. An archive missing from sha256sums.txt is rejected.
tar -C "$work/release/pkg" -czf "$work/release/$asset" stockade
printf '%s  other.tar.gz\n' "$(printf x | sha256sum | cut -d ' ' -f 1)" > "$work/release/sha256sums.txt"
if out="$(run_installer "$work/unlisted" 2>&1)"; then fail "unlisted archive was accepted"; fi
echo "$out" | grep -q "is not listed" || fail "expected a not-listed message: $out"
[ ! -e "$work/unlisted/stockade" ] || fail "unlisted archive left a binary behind"
pass=$((pass + 1))

echo "ok: $pass install tests passed"
