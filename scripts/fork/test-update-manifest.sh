#!/usr/bin/env bash
# Offline tests for scripts/fork/update-manifest.py.
# Usage: scripts/fork/test-update-manifest.sh
set -euo pipefail

script="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/update-manifest.py"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
fail() { echo "FAIL: $*" >&2; exit 1; }

printf 'x86' > "$work/stockade-linux-x86_64"
printf 'arm' > "$work/stockade-linux-aarch64"
printf '## Changes\n* one\n' > "$work/notes.md"

"$script" v1.2.3-stockade.4 "$work/notes.md" "$work" "$work/latest.json"
python3 -I - "$work/latest.json" "$(sha256sum "$work/stockade-linux-aarch64" | cut -d ' ' -f 1)" <<'PY' || fail "unexpected manifest"
import json, sys
m = json.load(open(sys.argv[1]))
assert m["version"] == "1.2.3-stockade.4"
assert m["protocol"] > 0 and m["endpoint_generation"] > 0
assert m["notes"] == "## Changes\n* one"
arm = m["assets"]["linux-aarch64"]
assert arm["sha256"] == sys.argv[2]
assert arm["url"].endswith("/releases/download/v1.2.3-stockade.4/stockade-linux-aarch64")
assert set(m["assets"]) == {"linux-x86_64", "linux-aarch64"}
PY
echo "ok: manifest"

: > "$work/empty.md"
if "$script" v1.2.3-stockade.4 "$work/empty.md" "$work" "$work/x.json" 2>/dev/null; then fail "empty notes accepted"; fi
if "$script" v1.2.3 "$work/notes.md" "$work" "$work/x.json" 2>/dev/null; then fail "plain upstream tag accepted"; fi
rm "$work/stockade-linux-aarch64"
if "$script" v1.2.3-stockade.4 "$work/notes.md" "$work" "$work/x.json" 2>/dev/null; then fail "missing binary accepted"; fi
echo "ok: rejects empty notes, a wrong tag and a missing binary"
