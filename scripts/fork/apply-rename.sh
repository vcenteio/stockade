#!/usr/bin/env bash
# Apply the stockade rename on top of the upstream herdr tree.
#
# Why this exists: stockade must run side by side with an installed herdr, so
# everything that would collide (binary name, config/state/socket/log
# directories, update endpoints) is renamed. A repo-wide rename would touch
# ~1400 files and conflict on every upstream sync, so only the collision
# points are changed, and they are changed by this script, not by hand.
#
# Properties:
#   * idempotent: running it twice changes nothing the second time.
#   * strict: if an anchor line is gone (upstream rewrote it) the script stops
#     with an error instead of silently skipping, so a sync never ends half
#     applied. Fix the anchor here, then rerun.
#   * minimal: HERDR_* environment variables, the `herdr` package name, crate
#     paths and docs are deliberately left alone.
#
# Usage: scripts/fork/apply-rename.sh [--check]
#   --check  change nothing; exit 1 if the tree is not fully renamed.

set -euo pipefail

FORK_BIN="stockade"
FORK_REPO="vcenteio/stockade"
FORK_RELEASES="https://github.com/${FORK_REPO}/releases/latest/download"

check_only=0
case "${1:-}" in
  "") ;;
  --check) check_only=1 ;;
  *) echo "usage: $0 [--check]" >&2; exit 2 ;;
esac

cd "$(git rev-parse --show-toplevel)"

pending=0

# replace FILE OLD NEW: exact, literal, expected to match exactly once.
replace() {
  local file="$1" old="$2" new="$3"
  python3 -I - "$file" "$old" "$new" "$check_only" <<'PY'
import sys
path, old, new, check_only = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4] == "1"
text = open(path, encoding="utf-8").read()
if old in text:
    count = text.count(old)
    if count != 1:
        sys.exit(f"apply-rename: {path}: anchor matches {count} times, expected 1:\n{old}")
    if check_only:
        print(f"pending: {path}")
        sys.exit(3)
    open(path, "w", encoding="utf-8").write(text.replace(old, new, 1))
    print(f"renamed: {path}")
elif new in text:
    pass  # already applied
else:
    sys.exit(f"apply-rename: {path}: anchor not found (upstream changed it?):\n{old}")
PY
}

run() {
  # `replace` exits 3 in --check mode when work is pending.
  local rc=0
  replace "$@" || rc=$?
  case "$rc" in
    0) ;;
    3) pending=1 ;;
    *) exit "$rc" ;;
  esac
}

# --- 1. Binary name -------------------------------------------------------
# Keep `[package] name = "herdr"` (lockfile and tooling stay untouched) and
# publish a differently named binary from the same entry point.
if grep -q '^\[\[bin\]\]' Cargo.toml; then
  :
elif [ "$check_only" = 1 ]; then
  echo "pending: Cargo.toml"; pending=1
else
  python3 -I - "$FORK_BIN" <<'PY'
import re, sys
name = sys.argv[1]
text = open("Cargo.toml", encoding="utf-8").read()
# Insert the [[bin]] table right before [dependencies], after [package].
marker = re.search(r"^\[dependencies\]", text, re.M)
if not marker:
    sys.exit("apply-rename: Cargo.toml: no [dependencies] anchor")
block = f'[[bin]]\nname = "{name}"\npath = "src/main.rs"\n\n'
open("Cargo.toml", "w", encoding="utf-8").write(text[:marker.start()] + block + text[marker.start():])
print("renamed: Cargo.toml")
PY
fi

# Integration tests and helper scripts address the binary by its Cargo name.
while IFS= read -r f; do
  if grep -q 'CARGO_BIN_EXE_herdr' "$f"; then
    if [ "$check_only" = 1 ]; then
      echo "pending: $f"; pending=1
    else
      sed -i "s/CARGO_BIN_EXE_herdr/CARGO_BIN_EXE_${FORK_BIN}/g" "$f"
      echo "renamed: $f"
    fi
  fi
done < <(grep -rl 'CARGO_BIN_EXE_herdr' tests src 2>/dev/null || true)

run scripts/smoke_live_handoff_sessions.sh \
  'target/debug/herdr}' "target/debug/${FORK_BIN}}"

# --- 2. Config, state, socket and log directories --------------------------
# Sockets (herdr.sock, herdr-client.sock), logs and session.json all live
# under config_dir()/state_dir(), which are both derived from this one name.
run src/config/io.rs \
'    if cfg!(debug_assertions) {
        "herdr-dev"
    } else {
        "herdr"
    }' \
"    if cfg!(debug_assertions) {
        \"${FORK_BIN}-dev\"
    } else {
        \"${FORK_BIN}\"
    }"

# Integration tests build the same directory names by hand, so they follow.
# Only directory names are touched: wrappers such as `bin.join("herdr")` that
# stand in for a binary on PATH are left alone.
if [ "$check_only" = 1 ]; then
  if grep -rqE '"herdr-dev[/"]|"herdr/config\.toml"|(config_home|config)\.join\("herdr"\)' tests; then
    echo "pending: tests/ directory names"
    pending=1
  fi
else
  python3 -I - "$FORK_BIN" <<'PYTESTS'
import pathlib, re, sys
name = sys.argv[1]
for path in sorted(pathlib.Path("tests").rglob("*.rs")):
    text = path.read_text(encoding="utf-8")
    out = text.replace('"herdr-dev"', f'"{name}-dev"')
    out = out.replace('"herdr-dev/', f'"{name}-dev/')
    out = out.replace('"herdr/config.toml"', f'"{name}/config.toml"')
    out = re.sub(r'((?:config_home|config)\.join\()"herdr"(\))', rf'\1"{name}"\2', out)
    out = re.sub(
        rf'("{name}-dev"\n\s*\}} else \{{\n\s*)"herdr"',
        rf'\1"{name}"',
        out,
    )
    if out != text:
        path.write_text(out, encoding="utf-8")
        print(f"renamed: {path}")
PYTESTS
fi

# The default log filter is keyed on the crate name, which is the binary name
# now. Without this the fork would log nothing unless HERDR_LOG is set.
run src/logging.rs \
  'EnvFilter::new("herdr=info")' \
  "EnvFilter::new(\"${FORK_BIN}=info\")"

# --- 2b. Process-identity environment variables ----------------------------
# The program writes these into every pane and plugin it spawns, and reads them
# back to find "its" server. If both products used the same names, a stockade
# started inside a herdr pane would talk to the herdr server (and be refused as
# "nested"), and a herdr CLI run inside a stockade pane would talk to stockade.
# Renaming exactly this family gives symmetric isolation. Deliberately NOT
# renamed: HERDR_PLUGIN_* (the plugin contract, so upstream plugins keep
# working), HERDR_CONFIG_PATH and HERDR_LOG (set by the user, not propagated),
# and test-only variables.
ENV_FAMILY='ENV|SOCKET_PATH|CLIENT_SOCKET_PATH|SESSION|PANE_ID|TAB_ID|WORKSPACE_ID|BIN_PATH'
ENV_TARGETS=(src tests scripts/release_perf_case.sh scripts/smoke_live_handoff_sessions.sh
  scripts/seed_navigator_demo.sh scripts/test_hermes_integration_asset.py)
UPPER_BIN="$(printf '%s' "$FORK_BIN" | tr '[:lower:]' '[:upper:]')"

if [ "$check_only" = 1 ]; then
  if grep -rIqwE --exclude=fork_isolation.rs --exclude=herdr_compat.rs "HERDR_(${ENV_FAMILY})" "${ENV_TARGETS[@]}"; then
    echo "pending: HERDR_* identity environment variables"
    pending=1
  fi
else
  python3 -I - "$UPPER_BIN" "$ENV_FAMILY" "${ENV_TARGETS[@]}" <<'PYENV'
import pathlib, re, sys
prefix, family, targets = sys.argv[1], sys.argv[2], sys.argv[3:]
# \b keeps HERDR_ENV_VAR, HERDR_ENV_VALUE and HERDR_PANE_ID_ENV_VAR untouched.
pattern = re.compile(rf"\bHERDR_({family})\b")
files = []
for target in targets:
    path = pathlib.Path(target)
    files += sorted(path.rglob("*")) if path.is_dir() else [path]
for path in files:
    # Fork-only files that keep the upstream names on purpose:
    #   fork_isolation.rs  simulates a herdr pane and asserts the names are inert
    #   herdr_compat.rs    re-exports the upstream names to plugin processes
    if not path.is_file() or path.name in ("fork_isolation.rs", "herdr_compat.rs"):
        continue
    try:
        text = path.read_text(encoding="utf-8")
    except UnicodeDecodeError:
        continue
    out = pattern.sub(rf"{prefix}_\1", text)
    if out != text:
        path.write_text(out, encoding="utf-8")
        print(f"renamed: {path}")
PYENV
fi

# --- 3. Update endpoints ----------------------------------------------------
# Without this, stockade would self-update into the official herdr binary and
# `remote attach` would install the official build on remote hosts.
for f in src/update.rs src/remote/attach.rs; do
  run "$f" \
    'const STABLE_UPDATE_MANIFEST_URL: &str = "https://herdr.dev/latest.json";' \
    "const STABLE_UPDATE_MANIFEST_URL: &str =
    \"${FORK_RELEASES}/latest.json\";"
  run "$f" \
    'const PREVIEW_UPDATE_MANIFEST_URL: &str = "https://herdr.dev/preview.json";' \
    "const PREVIEW_UPDATE_MANIFEST_URL: &str =
    \"${FORK_RELEASES}/preview.json\";"
done

run src/update.rs \
  'const HERDR_UPDATE_COMMAND: &str = "herdr update";' \
  "const HERDR_UPDATE_COMMAND: &str = \"${FORK_BIN} update\";"

# --- 4. Identification ------------------------------------------------------
# So that `--version` and `--help` say which build is running. Only these two
# strings: the rest of the user-facing text keeps the upstream wording.
run src/main.rs \
  'println!("herdr {}", crate::build_info::version());' \
  "println!(\"${FORK_BIN} {}\", crate::build_info::version());"
run src/main.rs \
  'println!("herdr — terminal workspace manager for AI coding agents");' \
  "println!(\"${FORK_BIN} — terminal workspace manager for AI coding agents\");"

# --- 5. Formatting ----------------------------------------------------------
# The fork name is longer than the upstream one, so some renamed lines need
# reflowing. cargo fmt is a no-op on an already formatted tree.
if [ "$check_only" = 0 ]; then
  cargo fmt
fi

if [ "$check_only" = 1 ]; then
  if [ "$pending" = 1 ]; then
    echo "apply-rename: tree is not fully renamed" >&2
    exit 1
  fi
  echo "apply-rename: tree is fully renamed"
fi
