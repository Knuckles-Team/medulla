#!/usr/bin/env python3
"""Digests and the build receipt of one builder job (MEDULLA-SDLC-R018.6).

    job_receipt.py tree-digest <dir>
    job_receipt.py receipt --target T --source-commit C --source-tree TREE \
        --toolchain-digest D --builder B --pass P --log FILE \
        --artifacts DIR... --out FILE
    job_receipt.py compare <receipt-a> <receipt-b>

A builder job takes a source tree digest, a toolchain digest and a target, and returns
artifacts, their digests, a log digest and this receipt. The receipt holds digests and
names only: it never holds an environment, a host path or a secret value.
The host that runs the job (arbora, MEDULLA-SDLC-R018.4) adds the principal, the
Release and the time of the record it writes to the engine. Standard library only.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import sys
from datetime import datetime, timezone
from pathlib import Path

#: Names a receipt may carry; anything else is refused, so no field smuggles a value.
RECEIPT_FIELDS = (
    "kind",
    "builder",
    "target",
    "source_commit",
    "source_tree",
    "toolchain_digest",
    "inputs_digest",
    "pass",
    "result",
    "log_digest",
    "artifact_set",
    "time",
)


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def tree_digest(root: Path) -> str:
    """One digest over every file name, file digest and link target below ``root``."""

    if not root.is_dir():
        raise SystemExit(f"TREE_MISSING: {root}")
    lines = []
    for path in sorted(root.rglob("*")):
        relative = path.relative_to(root).as_posix()
        if path.is_symlink():
            lines.append(f"L {relative} {os.readlink(path)}")
        elif path.is_file():
            lines.append(f"F {relative} {sha256_file(path)}")
    body = "\n".join(lines) + "\n"
    return hashlib.sha256(body.encode("utf-8")).hexdigest()


def inputs_digest(source_tree: str, toolchain_digest: str, target: str) -> str:
    """The job contract input: a source tree, a toolchain and a target, nothing else."""

    canonical = json.dumps(
        {"source_tree": source_tree, "target": target, "toolchain": toolchain_digest},
        sort_keys=True,
        separators=(",", ":"),
    )
    return hashlib.sha256(canonical.encode("utf-8")).hexdigest()


def artifact_set(directories: list[Path]) -> list[dict[str, object]]:
    """Every file of each directory, named ``<directory>/<file>``."""

    members: list[dict[str, object]] = []
    for directory in directories:
        if not directory.is_dir():
            raise SystemExit(f"ARTIFACT_DIRECTORY_MISSING: {directory}")
        files = [path for path in sorted(directory.iterdir()) if path.is_file()]
        if not files:
            raise SystemExit(f"ARTIFACT_SET_EMPTY: {directory}")
        members.extend(
            {
                "name": f"{directory.name}/{path.name}",
                "sha256": sha256_file(path),
                "size": path.stat().st_size,
            }
            for path in files
        )
    return members


def build_receipt(args: argparse.Namespace) -> dict[str, object]:
    log = Path(args.log)
    if not log.is_file():
        raise SystemExit(f"LOG_MISSING: {log}")
    time = args.time or datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    receipt: dict[str, object] = {
        "kind": "build",
        "builder": args.builder,
        "target": args.target,
        "source_commit": args.source_commit,
        "source_tree": args.source_tree,
        "toolchain_digest": args.toolchain_digest,
        "inputs_digest": inputs_digest(
            args.source_tree, args.toolchain_digest, args.target
        ),
        "pass": args.build_pass,
        "result": "passed",
        "log_digest": sha256_file(log),
        "artifact_set": artifact_set([Path(d) for d in args.artifacts]),
        "time": time,
    }
    assert tuple(receipt) == RECEIPT_FIELDS
    return receipt


def compare(first: Path, second: Path) -> list[str]:
    """Return the differences that make two builds of one input unequal."""

    a = json.loads(first.read_text())
    b = json.loads(second.read_text())
    problems: list[str] = []
    if a["inputs_digest"] != b["inputs_digest"]:
        problems.append("INPUTS_DIFFER: the two receipts name different inputs")
    members_a = {m["name"]: m["sha256"] for m in a["artifact_set"]}
    members_b = {m["name"]: m["sha256"] for m in b["artifact_set"]}
    for name in sorted(set(members_a) | set(members_b)):
        if name not in members_a or name not in members_b:
            problems.append(f"ARTIFACT_NAME_DIFFERS: {name}")
        elif members_a[name] != members_b[name]:
            problems.append(
                f"ARTIFACT_DIGEST_DIFFERS: {name} {members_a[name]} {members_b[name]}"
            )
    return problems


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    sub = parser.add_subparsers(dest="command", required=True)
    tree = sub.add_parser("tree-digest")
    tree.add_argument("directory")
    rec = sub.add_parser("receipt")
    rec.add_argument("--target", required=True)
    rec.add_argument("--source-commit", required=True)
    rec.add_argument("--source-tree", required=True)
    rec.add_argument("--toolchain-digest", required=True)
    rec.add_argument("--builder", required=True)
    rec.add_argument("--pass", dest="build_pass", required=True)
    rec.add_argument("--log", required=True)
    rec.add_argument("--artifacts", required=True, nargs="+")
    rec.add_argument("--out", required=True)
    rec.add_argument("--time")
    cmp_ = sub.add_parser("compare")
    cmp_.add_argument("first")
    cmp_.add_argument("second")
    args = parser.parse_args(argv)
    if args.command == "tree-digest":
        print(tree_digest(Path(args.directory)))
        return 0
    if args.command == "receipt":
        receipt = build_receipt(args)
        Path(args.out).write_text(json.dumps(receipt, indent=2) + "\n")
        print(args.out)
        return 0
    problems = compare(Path(args.first), Path(args.second))
    for problem in problems:
        print(problem)
    if problems:
        return 1
    print("builds_equal=passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
