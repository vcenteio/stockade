#!/bin/sh
# Install stockade from a GitHub release of the fork.
#
#   scripts/fork/install.sh                      latest release
#   scripts/fork/install.sh v0.9.5-stockade.1    a specific release
#
# The repository is private, so this uses the GitHub CLI with the login of the
# person installing: `gh auth login` first. If `gh` is missing it tries the
# public release URL, which only works once the repository is public.
#
# It also installs the stockade agent skill (skills/stockade/SKILL.md, shipped
# in the release archive) as <dir>/stockade/SKILL.md, so coding agents running
# inside stockade panes know how to drive it. Releases without the skill only
# install the binary.
#
# Environment:
#   STOCKADE_REPO         owner/name of the release repository (default vcenteio/stockade)
#   STOCKADE_INSTALL_DIR  where the binary goes (default $HOME/.local/bin)
#   STOCKADE_SKILL_DIRS   colon-separated skill directories (default
#                         $HOME/.claude/skills, plus $HOME/.agents/skills when
#                         $HOME/.agents exists); set it empty to skip the skill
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

if command -v gh >/dev/null 2>&1 && gh auth status >/dev/null 2>&1; then
  printf 'Downloading %s (%s) with gh...\n' "$ASSET" "$VERSION"
  download_with_gh || die "gh could not download the release from $REPO (does your account have access to it?)"
elif command -v curl >/dev/null 2>&1; then
  printf 'Downloading %s (%s) with curl...\n' "$ASSET" "$VERSION"
  download_with_curl || die "download failed. $REPO is private: install the GitHub CLI, run 'gh auth login' with an account that has access, and retry"
else
  die "need the GitHub CLI (gh, logged in) or curl"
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

# The agent skill. A failure here leaves the binary installed and only warns.
SKILL="skills/stockade/SKILL.md"
if [ -z "${STOCKADE_SKILL_DIRS+set}" ]; then
  STOCKADE_SKILL_DIRS="$HOME/.claude/skills"
  [ -d "$HOME/.agents" ] && STOCKADE_SKILL_DIRS="$STOCKADE_SKILL_DIRS:$HOME/.agents/skills"
fi
if [ -z "$STOCKADE_SKILL_DIRS" ]; then
  :
elif ! tar -tzf "$TMP/$ASSET" | grep -qx "$SKILL"; then
  printf 'Note: release %s has no agent skill; only the binary was installed.\n' "$VERSION"
elif ! tar -xzf "$TMP/$ASSET" -C "$TMP" "$SKILL"; then
  printf 'Warning: could not extract the agent skill from %s.\n' "$ASSET" >&2
else
  old_ifs="$IFS"
  IFS=:
  for dir in $STOCKADE_SKILL_DIRS; do
    [ -n "$dir" ] || continue
    target="$dir/stockade"
    if mkdir -p "$target" &&
      cp "$TMP/$SKILL" "$target/.SKILL.md.new.$$" &&
      mv -f "$target/.SKILL.md.new.$$" "$target/SKILL.md"; then
      printf 'Installed agent skill %s\n' "$target/SKILL.md"
    else
      rm -f "$target/.SKILL.md.new.$$"
      printf 'Warning: could not install the agent skill in %s.\n' "$target" >&2
    fi
  done
  IFS="$old_ifs"
fi

case ":$PATH:" in
  *":$INSTALL_DIR:"*) ;;
  *) printf '\nNote: %s is not on your PATH. Add it, for example:\n  export PATH="%s:$PATH"\n' "$INSTALL_DIR" "$INSTALL_DIR" ;;
esac
