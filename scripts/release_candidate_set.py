#!/usr/bin/env python3
"""Write candidate.json and SHA256SUMS of the candidate set (MEDULLA-CONTRACT-R070.13).

    release_candidate_set.py <dist> <images.json> <start proofs directory> <symbols>
    release_candidate_set.py --follow <dist> <start proofs directory> <symbols>
    release_candidate_set.py --notes
    release_candidate_set.py --version
    release_candidate_set.py --check <candidate set>

`pipelines-hook release-publish` reads both files. Every wheel and every platform of the
server image needs a start proof for exactly its digest. A native job of the run writes
it with `release_server_roundtrip.py --proof`. The set is refused without it.

The set also holds one symbol archive for the server in each wheel, found in <symbols>
by the build-id of that server (MEDULLA-CONTRACT-R060.7). A server without one, or a
Linux server that still holds its symbol table, refuses the set.

`.github/release-follows.json` names files that are published later for the same
version (MEDULLA-CONTRACT-R070.15). The set names them too, `--follow` freezes exactly
those files as a second set, and `--notes` prints them for the release notes.
`--version` prints the package version, and `--check` compares a finished set with this
tag, commit and version and with all its digests (MEDULLA-CONTRACT-R070.16).
"""

from __future__ import annotations

import datetime as dt
import hashlib
import json
import os
import re
import shutil
import sys
import zipfile
from pathlib import Path

import tomllib

ROOT = Path(__file__).resolve().parent.parent


def package_version(root: Path = ROOT) -> str:
    manifest = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))
    return manifest["package"]["version"]


def check(dist: Path) -> None:
    """Refuse a set of another commit, version or tag, or with other bytes."""
    lines = (dist / "SHA256SUMS").read_text(encoding="utf-8").splitlines()
    listed = {name: digest for digest, _, name in (x.partition("  ") for x in lines)}
    found = {p.name: sha256(p) for p in dist.iterdir() if p.name != "SHA256SUMS"}
    candidate = json.loads((dist / "candidate.json").read_text(encoding="utf-8"))
    tag = os.environ["GITHUB_REF_NAME"]
    named = {
        "digests": listed == found,
        "commit": candidate["commit"] == os.environ["GITHUB_SHA"],
        "version": f"v{candidate['version']}" == f"v{package_version()}" == tag,
        "release": candidate["github_release"]
        == {"repository": os.environ["GITHUB_REPOSITORY"], "tag": tag},
    }
    if wrong := [name for name, agrees in named.items() if not agrees]:
        raise SystemExit(f"CANDIDATE_SET_DIFFERS: {', '.join(wrong)}")
    print(f"candidate set {sha256(dist / 'SHA256SUMS')} belongs to {tag}")


def follows(root: Path = ROOT) -> list[dict]:
    """The files of this version that are published later; none without the file."""
    path = root / ".github" / "release-follows.json"
    if not path.is_file():
        return []
    entry = json.loads(path.read_text(encoding="utf-8"))
    if set(entry) != {"version", "decided", "reason", "files"} or not all(
        entry.values()
    ):
        raise SystemExit(
            "RELEASE_FOLLOWS_INVALID: needs a version, a date, a reason and files"
        )
    dt.date.fromisoformat(entry["decided"])
    version = package_version(root)
    if entry["version"] != version or not all(
        re.match(rf"medulla-{re.escape(version)}(-|\.tar\.gz$)", name)
        for name in entry["files"]
    ):
        raise SystemExit(
            f"RELEASE_FOLLOWS_INVALID: not for version {version}; remove {path.name}"
        )
    return [
        {"name": name, "decided": entry["decided"], "reason": entry["reason"]}
        for name in entry["files"]
    ]


def sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def start_proofs(dist: Path, platforms: dict, directory: Path) -> list[dict]:
    """The proof of each program in the set; a missing or foreign proof refuses."""
    programs = {path.name: f"sha256:{sha256(path)}" for path in dist.glob("*.whl")}
    programs |= platforms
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


def add_symbols(dist: Path, directory: Path) -> list[dict]:
    """Copy the symbol archive of the server in each wheel into the set and name it."""
    # -I keeps the folder of this script off sys.path.
    sys.path.insert(0, str(ROOT / "scripts"))
    from check_shipped_server import has_symbol_table
    from read_build_id import read_build_id

    found = []
    for wheel in sorted(dist.glob("*.whl")):
        with zipfile.ZipFile(wheel) as archive:
            members = set(archive.namelist())
            exe = "medulla/_bin/medulla-server"
            server = archive.read(exe if exe in members else f"{exe}.exe")
        if server[:4] == b"\x7fELF" and has_symbol_table(server):
            raise SystemExit(f"SHIPPED_SERVER_REFUSED: {wheel.name} holds symbols")
        build_id = read_build_id(server)
        archives = sorted(directory.glob(f"symbols-*-{build_id}.tar.zst"))
        if len(archives) != 1:
            raise SystemExit(
                f"SYMBOL_ARTIFACT_MISSING: {wheel.name} has {len(archives)} archives "
                f"for build-id {build_id}"
            )
        listed = archives[0].with_name(f"{archives[0].name}.sha256").read_text("utf-8")
        if listed.split()[0] != sha256(archives[0]):
            raise SystemExit(f"SYMBOL_ARTIFACT_DIGEST_MISMATCH: {archives[0].name}")
        shutil.copy(archives[0], dist)
        print(f"{wheel.name}: server of {len(server)} bytes, build-id {build_id}")
        found.append(
            {"name": wheel.name, "file": archives[0].name, "build_id": build_id}
        )
    return found


def main(argv: list[str]) -> int:
    if argv == ["--version"]:
        print(f"RELEASE_VERSION={package_version()}")
        return 0
    if argv[0] == "--check":
        check(Path(argv[1]))
        return 0
    later = follows()
    if argv == ["--notes"]:
        if later:
            print(
                f"Published later for the same version (decided {later[0]['decided']}):"
            )
            print()
            print("\n".join(f"- `{item['name']}`" for item in later))
            print()
            print(later[0]["reason"])
            print()
        return 0
    version = package_version()
    candidate: dict = {
        "commit": os.environ["GITHUB_SHA"],
        "version": version,
        "latest": False,
    }
    dist = Path(argv[1] if argv[0] == "--follow" else argv[0])
    present, named = {path.name for path in dist.iterdir()}, {i["name"] for i in later}
    if argv[0] == "--follow":
        if present != named:
            raise SystemExit(
                f"RELEASE_FOLLOWS_DIFFER: named {sorted(named)}, not {sorted(present)}"
            )
        candidate["starts"] = start_proofs(dist, {}, Path(argv[2]))
        candidate["symbols"] = add_symbols(dist, Path(argv[3]))
    else:
        if present & named:
            raise SystemExit(
                f"RELEASE_FOLLOWS_DIFFER: already here {sorted(present & named)}"
            )
        images = json.loads(Path(argv[1]).read_text(encoding="utf-8"))
        candidate |= {
            "latest": True,
            "images": images,
            "github_release": {
                "repository": os.environ["GITHUB_REPOSITORY"],
                "tag": f"v{version}",
            },
            "starts": start_proofs(dist, images["platforms"], Path(argv[2])),
            "symbols": add_symbols(dist, Path(argv[3])),
        }
        if later:
            candidate["follows"] = later
    text = json.dumps(candidate, indent=2) + "\n"
    (dist / "candidate.json").write_text(text, encoding="utf-8")
    files = sorted(path for path in dist.iterdir() if path.name != "SHA256SUMS")
    sums = "".join(f"{sha256(path)}  {path.name}\n" for path in files)
    (dist / "SHA256SUMS").write_text(sums, encoding="utf-8")
    print(sums, end="")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
