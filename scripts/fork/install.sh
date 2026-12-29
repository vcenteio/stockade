#!/bin/sh
# Install stockade from a GitHub release of the fork.
#
#   scripts/fork/install.sh                      latest release
#   scripts/fork/install.sh v0.9.5-stockade.1    a specific release
#
# Downloads with the GitHub CLI when it is logged in, otherwise (or if that
# fails) with curl from the public release URL.
#
# It also installs the agent skills shipped in the release archive as
# <dir>/<name>/SKILL.md, so coding agents running inside stockade panes know how
# to drive it (stockade) and how to follow a project's STEPS.md (stockade-steps).
# Releases without skills only install the binary.
#
# Environment:
#   STOCKADE_REPO         owner/name of the release repository (default vcenteio/stockade)
#   STOCKADE_INSTALL_DIR  where the binary goes (default $HOME/.local/bin)
#   STOCKADE_SKILL_DIRS   colon-separated skill directories (default
#                         $HOME/.claude/skills, plus $HOME/.agents/skills when
#                         $HOME/.agents exists); set it empty to skip the skills
set -eu

REPO="${STOCKADE_REPO:-vcenteio/stockade}"
INSTALL_DIR="${STOCKADE_INSTALL_DIR:-$HOME/.local/bin}"
VERSION="${1:-latest}"

die() {
  printf 'stockade install: %s\n' "$*" >&2
  exit 1
}

[ "$(uname -s)" = "Linux" ] || die "only Linux is supported (found $(uname -s))"
case "$(uname -m)" in
  x86_64 | amd64) ARCH=x86_64 ;;
  aarch64 | arm64) ARCH=aarch64 ;;
  *) die "unsupported architecture: $(uname -m)" ;;
esac

ASSET="stockade-linux-${ARCH}.tar.gz"
SUMS="sha256sums.txt"

if command -v sha256sum >/dev/null 2>&1; then
  sha256_of() { sha256sum "$1" | cut -d ' ' -f 1; }
elif command -v shasum >/dev/null 2>&1; then
  sha256_of() { shasum -a 256 "$1" | cut -d ' ' -f 1; }
else
  die "need sha256sum or shasum to verify the download"
fi

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT INT TERM

download_with_gh() {
  if [ "$VERSION" = "latest" ]; then
    gh release download -R "$REPO" -D "$TMP" -p "$ASSET" -p "$SUMS"
  else
    gh release download "$VERSION" -R "$REPO" -D "$TMP" -p "$ASSET" -p "$SUMS"
  fi
}

download_with_curl() {
  if [ "$VERSION" = "latest" ]; then
    base="https://github.com/$REPO/releases/latest/download"
  else
    base="https://github.com/$REPO/releases/download/$VERSION"
  fi
  curl -fsSL -o "$TMP/$ASSET" "$base/$ASSET" &&
    curl -fsSL -o "$TMP/$SUMS" "$base/$SUMS"
}

downloaded=0
if command -v gh >/dev/null 2>&1 && gh auth status >/dev/null 2>&1; then
  printf 'Downloading %s (%s) with gh...\n' "$ASSET" "$VERSION"
  if download_with_gh; then downloaded=1; fi
fi
if [ "$downloaded" = 0 ]; then
  command -v curl >/dev/null 2>&1 || die "could not download the release: need curl or a logged-in GitHub CLI (gh)"
  printf 'Downloading %s (%s) with curl...\n' "$ASSET" "$VERSION"
  download_with_curl || die "could not download $ASSET ($VERSION) from $REPO; check that the release exists"
fi

[ -s "$TMP/$ASSET" ] || die "$ASSET was not downloaded"
[ -s "$TMP/$SUMS" ] || die "$SUMS was not downloaded"

expected="$(awk -v f="$ASSET" '$2 == f { print $1 }' "$TMP/$SUMS")"
[ -n "$expected" ] || die "$ASSET is not listed in $SUMS"
actual="$(sha256_of "$TMP/$ASSET")"
[ "$expected" = "$actual" ] || die "checksum mismatch for $ASSET (expected $expected, got $actual); nothing was installed"

tar -xzf "$TMP/$ASSET" -C "$TMP" stockade || die "could not extract stockade from $ASSET"
[ -x "$TMP/stockade" ] || chmod +x "$TMP/stockade"

mkdir -p "$INSTALL_DIR"
# Copy next to the target, then rename: a running stockade keeps its old inode
# and the replacement is atomic.
cp "$TMP/stockade" "$INSTALL_DIR/.stockade.new.$$"
mv -f "$INSTALL_DIR/.stockade.new.$$" "$INSTALL_DIR/stockade"

printf 'Installed %s\n' "$INSTALL_DIR/stockade"
"$INSTALL_DIR/stockade" --version || true

# The agent skills. A failure here leaves the binary installed and only warns.
SKILLS="stockade stockade-steps"
if [ -z "${STOCKADE_SKILL_DIRS+set}" ]; then
  STOCKADE_SKILL_DIRS="$HOME/.claude/skills"
  [ -d "$HOME/.agents" ] && STOCKADE_SKILL_DIRS="$STOCKADE_SKILL_DIRS:$HOME/.agents/skills"
fi
has_skill() {
  tar -tzf "$TMP/$ASSET" | grep -qx "skills/$1/SKILL.md"
}
if [ -n "$STOCKADE_SKILL_DIRS" ] && ! has_skill stockade; then
  printf 'Note: release %s has no agent skill; only the binary was installed.\n' "$VERSION"
fi
for name in $SKILLS; do
  skill="skills/$name/SKILL.md"
  if [ -z "$STOCKADE_SKILL_DIRS" ] || ! has_skill "$name"; then
    continue
  fi
  if ! tar -xzf "$TMP/$ASSET" -C "$TMP" "$skill"; then
    printf 'Warning: could not extract the agent skill %s from %s.\n' "$name" "$ASSET" >&2
    continue
  fi
  old_ifs="$IFS"
  IFS=:
  for dir in $STOCKADE_SKILL_DIRS; do
    [ -n "$dir" ] || continue
    target="$dir/$name"
    if mkdir -p "$target" &&
      cp "$TMP/$skill" "$target/.SKILL.md.new.$$" &&
      mv -f "$target/.SKILL.md.new.$$" "$target/SKILL.md"; then
      printf 'Installed agent skill %s\n' "$target/SKILL.md"
    else
      rm -f "$target/.SKILL.md.new.$$"
      printf 'Warning: could not install the agent skill in %s.\n' "$target" >&2
    fi
  done
  IFS="$old_ifs"
done

# Agents rarely load the steps skill on their own. src/cli/skill.rs prints the same advice.
if [ -n "$STOCKADE_SKILL_DIRS" ] && has_skill stockade-steps &&
  ! grep -qs stockade-steps "$HOME/.claude/CLAUDE.md"; then
  cat <<'ADVICE'

To have agents follow a project's STEPS.md from the first task, add this line to their global
instructions (~/.claude/CLAUDE.md for Claude Code) or to the project's AGENTS.md or CLAUDE.md:
  When a project has a STEPS.md, follow its steps for every task and report them with the stockade-steps skill.
ADVICE
fi

case ":$PATH:" in
  *":$INSTALL_DIR:"*) ;;
  *) printf '\nNote: %s is not on your PATH. Add it, for example:\n  export PATH="%s:$PATH"\n' "$INSTALL_DIR" "$INSTALL_DIR" ;;
esac
