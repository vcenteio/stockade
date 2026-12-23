#!/usr/bin/env python3
"""Write latest.json, the manifest `stockade update` reads from the latest release.

Usage: scripts/fork/update-manifest.py <tag> <notes-file> <binaries-dir> <output>

<binaries-dir> holds the raw binaries, named stockade-linux-<arch>. The format is
`UpdateManifest` in src/update.rs.
"""

import hashlib
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
REPO = "vcenteio/stockade"
ARCHES = ("x86_64", "aarch64")


def constant(path: str, name: str) -> int:
    match = re.search(rf"^pub const {name}: u32 = (\d+);", (ROOT / path).read_text(), re.M)
    if not match:
        sys.exit(f"update-manifest: {name} not found in {path} (upstream changed it?)")
    return int(match.group(1))


def main() -> None:
    if len(sys.argv) != 5:
        sys.exit(__doc__)
    tag, notes_file, binaries, output = sys.argv[1:]
    if not re.fullmatch(r"v\d+\.\d+\.\d+-stockade\.\d+", tag):
        sys.exit(f"update-manifest: unexpected tag {tag}")
    notes = Path(notes_file).read_text(encoding="utf-8").strip()
    if not notes:
        sys.exit("update-manifest: release notes are empty; the updater rejects that")

    assets = {}
    for arch in ARCHES:
        binary = Path(binaries) / f"stockade-linux-{arch}"
        assets[f"linux-{arch}"] = {
            "url": f"https://github.com/{REPO}/releases/download/{tag}/{binary.name}",
            "sha256": hashlib.sha256(binary.read_bytes()).hexdigest(),
        }
    manifest = {
        "version": tag.removeprefix("v"),
        "protocol": constant("src/protocol/wire.rs", "PROTOCOL_VERSION"),
        "endpoint_generation": constant("src/protocol/endpoint.rs", "ENDPOINT_PROTOCOL_GENERATION"),
        "notes": notes,
        "assets": assets,
    }
    Path(output).write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
