#!/usr/bin/env bash
# Validate a stockade release tag and print the build identity for it.
#
# Tags look like v<upstream-version>-stockade.<n>, for example v0.9.5-stockade.1.
# <upstream-version> must equal the version in Cargo.toml (the herdr release this
# fork is based on), so a release cannot go out on a stale base by accident.
#
# Cargo.toml itself keeps the plain three-part version: src/update.rs parses it
# with Version::current() and panics on anything else. The "-stockade.<n>" part
# reaches the binary through HERDR_BUILD_CHANNEL=stockade and HERDR_BUILD_ID=<n>,
# which src/build_info.rs appends to the base version.
#
# Usage: scripts/fork/release-version.sh <tag>
# Prints: build_id=<n>   (suitable for appending to $GITHUB_OUTPUT)
set -euo pipefail

tag="${1:?usage: release-version.sh <tag>}"
cd "$(dirname "${BASH_SOURCE[0]}")/../.."

re='^v([0-9]+\.[0-9]+\.[0-9]+)-stockade\.(0|[1-9][0-9]*)$'
if [[ ! $tag =~ $re ]]; then
  echo "error: tag '$tag' must look like v<upstream-version>-stockade.<n>, e.g. v0.9.5-stockade.1" >&2
  exit 1
fi
base="${BASH_REMATCH[1]}"
build_id="${BASH_REMATCH[2]}"

cargo_version="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)"
if [[ $base != "$cargo_version" ]]; then
  echo "error: tag base version $base does not match Cargo.toml version $cargo_version" >&2
  echo "       (sync with upstream first, or tag v${cargo_version}-stockade.<n>)" >&2
  exit 1
fi

echo "build_id=$build_id"
