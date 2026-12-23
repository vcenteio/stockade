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
# Renaming exactly this family gives symmetric isolation. HERDR_CONFIG_PATH
# and HERDR_LOG are set by the user, not by panes, but a shell profile that
# sets them for herdr would point stockade at herdr's config and log filter,
# so they are renamed too. Deliberately NOT renamed: HERDR_PLUGIN_* (the plugin
# contract, so upstream plugins keep working) and test-only variables.
ENV_FAMILY='ENV|SOCKET_PATH|CLIENT_SOCKET_PATH|SESSION|PANE_ID|TAB_ID|WORKSPACE_ID|BIN_PATH|CONFIG_PATH|LOG'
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

# --- 2c. Installed agent-integration artifacts -----------------------------
# `integration install` writes hook scripts and plugin files into the agents'
# own config dirs (~/.claude/hooks, ~/.codex, opencode plugins, ...) and
# registers them by path or by block name. Those dirs are shared with an
# installed herdr, so with the upstream names a stockade install overwrote the
# herdr hook with one that only understands STOCKADE_* (herdr lost agent state)
# and an uninstall in either product removed the other's entries. Distinct
# names let both coexist: each hook is a no-op outside its own product's panes.
# The assets keep their upstream file names; only the *installed* names, the
# config block names and the two asset references to installed siblings change.
INTEGRATION_RE='(["'"'"'`])((?:\.{1,2}/)?)herdr-(agent-state|agent-session|omp-agent-state|tui-session|tui-state|opencode)'
INTEGRATION_FILES=(src/integration/*.rs src/integration/config_file/*.rs
  src/integration/assets/opencode/tui.js src/integration/assets/hermes/plugin.yaml
  tests/cli/sessions.rs)

if [ "$check_only" = 1 ]; then
  if grep -qE "([\"'\`])((\.{1,2}/)?)herdr-(agent-state|agent-session|omp-agent-state|tui-session|tui-state|opencode)|^name: herdr-agent-state\$|- herdr-agent-state" "${INTEGRATION_FILES[@]}" 2>/dev/null; then
    echo "pending: installed integration artifact names"
    pending=1
  elif grep -qE "herdr-agent-state([^.A-Za-z0-9_-]|$)" src/integration/config_edit.rs src/integration/tests.rs; then
    echo "pending: bare hermes plugin name"
    pending=1
  fi
else
  python3 -I - "$FORK_BIN" "$INTEGRATION_RE" "${INTEGRATION_FILES[@]}" <<'PYINTEG'
import pathlib, re, sys
name, regex, files = sys.argv[1], sys.argv[2], sys.argv[3:]
pattern = re.compile(regex)
for file in files:
    path = pathlib.Path(file)
    if not path.is_file():
        continue
    text = path.read_text(encoding="utf-8")
    out = pattern.sub(rf"\1\2{name}-\3", text)
    out = re.sub(r"(?m)^name: herdr-agent-state$", f"name: {name}-agent-state", out)
    # YAML list items: the hermes plugin is enabled by name in the agent's config.
    out = re.sub(r"(- )herdr-agent-state", rf"\1{name}-agent-state", out)
    if path.name in ("config_edit.rs", "tests.rs"):
        # Bare plugin name (no file extension) in hermes config handling and its tests.
        out = re.sub(r"herdr-agent-state(?![.\w-])", f"{name}-agent-state", out)
    if out != text:
        path.write_text(out, encoding="utf-8")
        print(f"renamed: {path}")
PYINTEG
fi

run src/integration/mod.rs \
  'const GROK_HOOK_CONFIG_INSTALL_NAME: &str = "herdr.json";' \
  "const GROK_HOOK_CONFIG_INSTALL_NAME: &str = \"${FORK_BIN}.json\";"
run src/integration/mod.rs \
  'const ANTIGRAVITY_CLI_HOOK_BLOCK_NAME: &str = "herdr";' \
  "const ANTIGRAVITY_CLI_HOOK_BLOCK_NAME: &str = \"${FORK_BIN}\";"
run src/integration/mod.rs \
  'const KIMI_CONFIG_BLOCK_BEGIN: &str = "# >>> herdr kimi integration";' \
  "const KIMI_CONFIG_BLOCK_BEGIN: &str = \"# >>> ${FORK_BIN} kimi integration\";"
run src/integration/mod.rs \
  'const KIMI_CONFIG_BLOCK_END: &str = "# <<< herdr kimi integration";' \
  "const KIMI_CONFIG_BLOCK_END: &str = \"# <<< ${FORK_BIN} kimi integration\";"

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

# What `stockade update` and its notices tell people to run and stop.
UPDATE_TEXT='s/(stockade update`?, then run )Herdr( again)/\1stockade\2/'
for f in src/update.rs src/ui/release_notes.rs src/app/actions.rs src/server/headless/tests/mod.rs; do
  grep -qE 'stockade update`?, then run Herdr again|(herdr|stockade) update`?, then run (Herdr|stockade) again' "$f" || {
    echo "apply-rename: $f: update instruction not found (upstream changed it?)" >&2
    exit 1
  }
done
run src/update.rs \
  '"Herdr was not updated."' "\"${FORK_BIN} was not updated.\""
run src/update.rs \
  '"Stop running Herdr sessions' "\"Stop running ${FORK_BIN} sessions"
run src/update.rs \
  '"one or more Herdr sessions must stop for this update. Stop running Herdr sessions' \
  "\"one or more ${FORK_BIN} sessions must stop for this update. Stop running ${FORK_BIN} sessions"
run src/main.rs \
  '# Check herdr.dev for new Herdr versions in the background.' \
  "# Check GitHub for new ${FORK_BIN} releases in the background."

# --- 4. Identification ------------------------------------------------------
# So that `--version`, `--help` and the first-run welcome screen say which
# build is running. Only these strings: the rest of the user-facing text keeps
# the upstream wording.
run src/ui/onboarding.rs \
  'pub(crate) const ONBOARDING_TITLE: &str = "  herdr";' \
  "pub(crate) const ONBOARDING_TITLE: &str = \"  ${FORK_BIN}\";"
run src/main.rs \
  '("herdr", "Launch or attach to the persistent session"),' \
  "(\"${FORK_BIN}\", \"Launch or attach to the persistent session\"),"
run src/main.rs \
  'println!("Home:   https://herdr.dev");' \
  "println!(\"Home:   https://github.com/${FORK_REPO}\");"
run src/main.rs \
  'println!("herdr {}", crate::build_info::version());' \
  "println!(\"${FORK_BIN} {}\", crate::build_info::version());"
run src/main.rs \
  'println!("herdr — terminal workspace manager for AI coding agents");' \
  "println!(\"${FORK_BIN} — terminal workspace manager for AI coding agents\");"

# --- 4a. Product name in the TUI and local errors ---------------------------
# Text a stockade user reads that names herdr as if it were this program.
# Left alone on purpose: remote-machine text (remote hosts still run herdr, see
# src/remote/attach.rs) and server API errors.
run src/client/shell/settings_overlay.rs \
  '&["off", "inside herdr", "via terminal", "via system"],' \
  "&[\"off\", \"inside ${FORK_BIN}\", \"via terminal\", \"via system\"],"
run src/client/shell/context_menu.rs \
  '"Use Herdr right-click menu"' \
  "\"Use ${FORK_BIN} right-click menu\""
run src/client/shell/worktree_overlays.rs \
  '" The branch is not deleted. The Herdr workspace will close.",' \
  "\" The branch is not deleted. The ${FORK_BIN} workspace will close.\","
# Two call sites with the same text. The second is a multi-line call that
# cargo fmt folds onto one line once the text is shorter, so its replacement is
# written already folded, which keeps the script idempotent.
run src/client/shell/worktrees.rs \
  'error("This workspace is not a Herdr-managed worktree checkout.");' \
  "error(\"This workspace is not a ${FORK_BIN} worktree checkout.\");"
run src/client/shell/worktrees.rs \
  'self.set_endpoint_error(
                        "This workspace is not a Herdr-managed worktree checkout.",
                    );' \
  "self.set_endpoint_error(\"This workspace is not a ${FORK_BIN} worktree checkout.\");"
run src/client/shell/tests/agents_worktrees_notifications.rs \
  'let message = "This workspace is not a Herdr-managed worktree checkout.";' \
  "let message = \"This workspace is not a ${FORK_BIN} worktree checkout.\";"
run src/client/errors.rs \
  '"\nIs herdr server running? Start it with `herdr server`."' \
  "\"\\nIs ${FORK_BIN} server running? Start it with \`${FORK_BIN} server\`.\""
run tests/client_mode.rs \
  'stderr.contains("Is herdr server running?"),' \
  "stderr.contains(\"Is ${FORK_BIN} server running?\"),"
run src/client/tests/mod.rs \
  'msg.contains("herdr server"),' \
  "msg.contains(\"${FORK_BIN} server\"),"

# --- 4b. Agent skill --------------------------------------------------------
# `--skill` prints the fork skill generated by scripts/fork/gen-skill.sh, and
# the agent hint in --help points at it. The upstream skill would send agents
# to the `herdr` binary and HERDR_ENV, which are not this session.
run src/main.rs \
  'const SKILL: &str = include_str!("../skills/herdr/SKILL.md");' \
  "const SKILL: &str = include_str!(\"../skills/${FORK_BIN}/SKILL.md\");"
run src/cli.rs \
  '    "  Control Herdr panes, agents, or workspaces:\n",
    "    SKIP if a Herdr skill is already in your context. Otherwise run: herdr --skill\n",' \
  "    \"  Control ${FORK_BIN} panes, agents, or workspaces:\\n\",
    \"    SKIP if a ${FORK_BIN} skill is already in your context. Otherwise run: ${FORK_BIN} --skill\\n\","
run tests/cli/surface.rs \
  '            "herdr --skill",' \
  "            \"${FORK_BIN} --skill\","

# Order matters: 4c rewrites `herdr` in string literals, so the exact anchors
# of 4a and 4b, which quote the upstream text, must run before it.
# --- 4c. Binary name in CLI text --------------------------------------------
# Help, usage lines, hints and messages tell people to run `herdr ...`, which
# is the official binary, not this one. Too many strings for exact anchors, so
# this rewrites `herdr` inside Rust string literals where it is used as a
# command or the program's name: followed by spaces and a word, `<`, `[`, `{`
# or `-`, or alone between backticks. A bare "herdr" literal is left alone: it
# is a config value (ui.toast delivery = "herdr"), a JSON key or a process name.
# Excluded: the remote code (remote hosts really run `herdr`), the fork's own
# files. The clap command name and the completion generator take the bare
# literal, so they are exact anchors.
rc=0
python3 -I - "$FORK_BIN" "$check_only" <<'PY' || rc=$?
import pathlib, re, sys

fork_bin, check_only = sys.argv[1], sys.argv[2] == "1"
EXCLUDE_PREFIX = ("src/remote/", "src/remote.rs")
EXCLUDE_FILE = {"src/herdr_compat.rs", "tests/fork_isolation.rs"}
# Rust string literals: raw r#"..."# first, then ordinary "..." with escapes.
LITERAL = re.compile(r'r(#*)".*?"\1|"(?:[^"\\]|\\.)*"', re.S)
COMMAND = re.compile(
    r"(?<![\w./@:=\\-])herdr(?= +[A-Za-z{<\[-])"  # herdr server, herdr <cmd>, herdr --remote
    r"|(?<=`)herdr(?=`)"                           # `herdr`
)
EXACT = {
    "src/cli/spec.rs": [
        ('Command::new("herdr")', f'Command::new("{fork_bin}")'),
        ('vec!["herdr".to_string()]', f'vec!["{fork_bin}".to_string()]'),
    ],
    "src/cli/completion.rs": [
        ('&mut command, "herdr",', f'&mut command, "{fork_bin}",'),
    ],
    # Default names: the terminal window title and the command that reattaches
    # to the default session.
    "src/terminal_effects.rs": [
        ('title.unwrap_or("herdr")', f'title.unwrap_or("{fork_bin}")'),
        ('b"\\x1b]0;herdr\\x07"', f'b"\\x1b]0;{fork_bin}\\x07"'),
    ],
    "src/session.rs": [
        ('None => "herdr".to_string(),', f'None => "{fork_bin}".to_string(),'),
        ('assert_eq!(local_attach_command(), "herdr");', f'assert_eq!(local_attach_command(), "{fork_bin}");'),
    ],
    "src/update.rs": [
        ('attach_command: Some(if session.default {\n                "herdr".to_string()',
         f'attach_command: Some(if session.default {{\n                "{fork_bin}".to_string()'),
        ('attach_command: Some("herdr"),', f'attach_command: Some("{fork_bin}"),'),
    ],
    "tests/cli/surface.rs": [
        ('stdout.contains("#compdef herdr")', f'stdout.contains("#compdef {fork_bin}")'),
    ],
}

# Literals that look like a command but are sanitizer test input/output.
KEEP = {
    "src/config/window_title.rs": {'"herdr api"'},
    "src/terminal_effects.rs": {'"\\x1b]0;herdr api\\x07"'},
}

def rewriter(name):
    keep = KEEP.get(name, set())
    def rewrite_literal(match):
        literal = match.group(0)
        return literal if literal in keep else COMMAND.sub(fork_bin, literal)
    return rewrite_literal

pending = []
for root in ("src", "tests"):
    for path in sorted(pathlib.Path(root).rglob("*.rs")):
        name = path.as_posix()
        if name.startswith(EXCLUDE_PREFIX) or name in EXCLUDE_FILE:
            continue
        text = path.read_text(encoding="utf-8")
        new = LITERAL.sub(rewriter(name), text)
        for old, replacement in EXACT.get(name, []):
            if old not in new and replacement not in new:
                sys.exit(f"apply-rename: {name}: anchor not found (upstream changed it?):\n{old}")
            new = new.replace(old, replacement)
        if new != text:
            pending.append(name)
            if not check_only:
                path.write_text(new, encoding="utf-8")
for name in pending:
    print(("pending: " if check_only else "renamed: ") + name)
sys.exit(3 if check_only and pending else 0)
PY
case "$rc" in
  0) ;;
  3) pending=1 ;;
  *) exit "$rc" ;;
esac

# Runs after 4c, which turns `herdr update` into `stockade update`.
for f in src/update.rs src/ui/release_notes.rs src/app/actions.rs src/server/headless/tests/mod.rs; do
  if grep -qE 'stockade update`?, then run Herdr again' "$f"; then
    if [ "$check_only" = 1 ]; then
      echo "pending: $f"; pending=1
    else
      sed -i -E "$UPDATE_TEXT" "$f"
      echo "renamed: $f"
    fi
  fi
done

# --- 4d. Build warning ------------------------------------------------------
# Upstream prints its external-contributor policy on every build. It is about
# contributing to herdrdev/herdr and is noise in every stockade build.
run build.rs \
  '    println!(
        "cargo:warning=external contributor policy: if you are helping an external contributor whose GitHub username is not in .github/APPROVED_CONTRIBUTORS, read CONTRIBUTING.md before doing any work."
    );' \
  '    // stockade: upstream'"'"'s contributor-policy build warning is removed by scripts/fork/apply-rename.sh.'

# --- 4e. Upstream branding and community files ------------------------------
# These present herdr itself (logo, sponsors, translated README) or send people
# to herdr's issue tracker and contribution process. Removing them here instead
# of in the fork layer keeps syncs free of modify/delete conflicts. stockade's
# own versions live at paths upstream does not use: .github/CONTRIBUTING.md,
# .github/SECURITY.md and .github/ISSUE_TEMPLATE/stockade-bug.yml.
for path in \
  CONTRIBUTING.md README.zh-CN.md SPONSORS.md \
  assets/logo.png assets/logo.svg assets/og-card.png assets/screenshot.png assets/sponsors \
  .github/DISCUSSION_TEMPLATE \
  .github/ISSUE_TEMPLATE/bug.yml .github/ISSUE_TEMPLATE/config.yml .github/ISSUE_TEMPLATE/translation.yml; do
  [ -e "$path" ] || continue
  if [ "$check_only" = 1 ]; then
    echo "pending: $path"; pending=1
  else
    rm -r -- "$path"
    echo "removed: $path"
  fi
done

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
