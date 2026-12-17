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
tar -C "$work/release/pkg" -czf "$work/release/$asset" stockade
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
run_installer() { PATH="$work/bin:$PATH" STOCKADE_INSTALL_DIR="$1" sh "$installer" "${@:2}"; }

# 1. A matching checksum installs an executable binary.
out="$(run_installer "$work/ok" 2>&1)" || fail "valid release should install: $out"
[ -x "$work/ok/stockade" ] || fail "binary missing after a valid install"
echo "$out" | grep -q "stockade 0.0.0-test" || fail "installed binary did not run: $out"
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
