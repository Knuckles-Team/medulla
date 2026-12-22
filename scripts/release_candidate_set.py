#!/usr/bin/env python3
"""Write candidate.json and SHA256SUMS of the candidate set (MEDULLA-CONTRACT-R070.13).

    release_candidate_set.py <dist> <images.json> <start proofs directory>

`pipelines-hook release-publish` reads both files. Every wheel and every platform of the
server image needs a start proof for exactly its digest. A native job of the run writes
it with `release_server_roundtrip.py --proof`. The set is refused without it.
"""

from __future__ import annotations

import hashlib
import json
import os
import sys
from pathlib import Path


def sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def start_proofs(dist: Path, images: dict, directory: Path) -> list[dict]:
    """The proof of each program in the set; a missing or foreign proof refuses."""
    programs = {path.name: f"sha256:{sha256(path)}" for path in dist.glob("*.whl")}
    programs |= images["platforms"]
    proofs: dict[str, dict] = {}
    for path in sorted(directory.glob("*.json")):
        proof = json.loads(path.read_text(encoding="utf-8"))
        name = proof["name"]
        if name in proofs or programs.get(name) != proof["digest"]:
            raise SystemExit(
                f"START_PROOF_FOREIGN: {path.name} does not prove one file of this set"
            )
        proofs[name] = proof
    if missing := sorted(programs.keys() - proofs.keys()):
        raise SystemExit(f"START_PROOF_MISSING: nothing started {', '.join(missing)}")
    return [proofs[name] for name in sorted(proofs)]


def main(argv: list[str]) -> int:
    dist, images_file, proofs = map(Path, argv)
    images = json.loads(images_file.read_text(encoding="utf-8"))
    tag = os.environ["GITHUB_REF_NAME"]
    candidate = {
        "commit": os.environ["GITHUB_SHA"],
        "version": tag.removeprefix("v"),
        "latest": True,
        "images": images,
        "github_release": {"repository": os.environ["GITHUB_REPOSITORY"], "tag": tag},
        "starts": start_proofs(dist, images, proofs),
    }
    text = json.dumps(candidate, indent=2) + "\n"
    (dist / "candidate.json").write_text(text, encoding="utf-8")
    files = sorted(path for path in dist.iterdir() if path.name != "SHA256SUMS")
    sums = "".join(f"{sha256(path)}  {path.name}\n" for path in files)
    (dist / "SHA256SUMS").write_text(sums, encoding="utf-8")
    print(sums, end="")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
