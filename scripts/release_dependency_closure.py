#!/usr/bin/env python3
"""Build release artifacts from the dependencies their crates declare.

MEDULLA-CONTRACT-R069.5.

The generated workspace-hack crate (MEDULLA-CONTRACT-R069) depends on the union of every
member's dependencies and features, so a development build of one crate reuses the
workspace's compiled dependencies. A release artifact is the opposite case: the engine
wheel and the server executable are built once per platform from a cold target, and the
union made the wheel compile the query, dataframe, benchmark and HTTP stacks its crates
never use. A release job runs this script once, before any compile step, and the build
then sees the same empty generated crate that `cargo hakari disable` would leave.

Two edits, both deterministic, so the primary and reproduction passes see identical
trees:

1. In `crates/medulla-workspace-hack/Cargo.toml`, everything between the
   `### BEGIN HAKARI SECTION` and `### END HAKARI SECTION` markers is removed.
2. In `Cargo.lock`, the `dependencies` list of the `medulla-workspace-hack` package is
   removed. Every package that list named must still be named by another package in the
   lock, so the lock still resolves exactly and `cargo --locked` accepts it.

The script refuses, and changes nothing, when either marker or the lock entry is
missing, or when a dependency is reachable only through the generated crate. Running it
twice is a no-op the second time.
"""

from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

HACK = "medulla-workspace-hack"
BEGIN = "### BEGIN HAKARI SECTION"
END = "### END HAKARI SECTION"


class ClosureError(Exception):
    """A release tree this script cannot reduce safely."""


def strip_manifest(text: str) -> str:
    """Remove the generated dependency sections between the hakari markers."""
    begin = text.find(BEGIN)
    end = text.find(END)
    if begin < 0 or end < 0 or end < begin:
        raise ClosureError(f"{HACK}/Cargo.toml has no '{BEGIN}' ... '{END}' section")
    head = text[: begin + len(BEGIN)]
    return head + "\n" + text[end:]


_PACKAGE = re.compile(r"(?ms)^\[\[package\]\]\n.*?(?=^\[\[package\]\]\n|\Z)")
_DEPS = re.compile(r"(?ms)^dependencies = \[\n(.*?)^\]\n")


def _blocks(lock: str) -> list[re.Match[str]]:
    return list(_PACKAGE.finditer(lock))


def _name(block: str) -> str:
    match = re.search(r'(?m)^name = "([^"]+)"$', block)
    return match.group(1) if match else ""


def _deps(block: str) -> list[str]:
    match = _DEPS.search(block)
    if not match:
        return []
    return re.findall(r'^ "([^"]+)",?$', match.group(1), flags=re.M)


def _version(block: str) -> str:
    match = re.search(r'(?m)^version = "([^"]+)"$', block)
    return match.group(1) if match else ""


def _unreachable_without(
    blocks: list[re.Match[str]], target: re.Match[str]
) -> list[str]:
    """Lock packages no path package reaches once `target` names nothing.

    Path packages (workspace members and in-tree patches) have no `source` line and are
    the roots of the resolve; a lock entry is referenced as `name` or `name version`.
    """
    index: dict[str, list[int]] = {}
    for i, block in enumerate(blocks):
        text = block.group(0)
        name, version = _name(text), _version(text)
        index.setdefault(name, []).append(i)
        index.setdefault(f"{name} {version}", []).append(i)
    seen: set[int] = set()
    stack = [
        i
        for i, block in enumerate(blocks)
        if not re.search(r"(?m)^source = ", block.group(0))
    ]
    while stack:
        i = stack.pop()
        if i in seen:
            continue
        seen.add(i)
        if blocks[i] is target:
            continue
        for dep in _deps(blocks[i].group(0)):
            key = dep.split(" (", 1)[0]
            stack.extend(index.get(key, []))
    return sorted(
        f"{_name(b.group(0))} {_version(b.group(0))}"
        for i, b in enumerate(blocks)
        if i not in seen
    )


def strip_lock(lock: str) -> str:
    """Drop the generated crate's dependency list, refusing an orphaned dependency."""
    blocks = _blocks(lock)
    hack = [b for b in blocks if _name(b.group(0)) == HACK]
    if len(hack) != 1:
        raise ClosureError(f"Cargo.lock has {len(hack)} '{HACK}' packages, expected 1")
    target = hack[0]
    removed = _deps(target.group(0))
    if not removed:
        return lock
    orphans = _unreachable_without(blocks, target)
    if orphans:
        raise ClosureError(
            "these lock entries are reachable only through the generated crate, so the "
            "reduced lock would not resolve under --locked: " + ", ".join(orphans)
        )
    reduced = _DEPS.sub("", target.group(0), count=1)
    return lock[: target.start()] + reduced + lock[target.end() :]


def reduce_tree(root: Path) -> bool:
    """Apply both edits under `root`; return whether anything changed."""
    manifest = root / "crates" / HACK / "Cargo.toml"
    lock = root / "Cargo.lock"
    old_manifest = manifest.read_text(encoding="utf-8")
    old_lock = lock.read_text(encoding="utf-8")
    new_manifest = strip_manifest(old_manifest)
    new_lock = strip_lock(old_lock)
    changed = new_manifest != old_manifest or new_lock != old_lock
    manifest.write_text(new_manifest, encoding="utf-8")
    lock.write_text(new_lock, encoding="utf-8")
    return changed


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--root", type=Path, default=Path(__file__).resolve().parents[1]
    )
    args = parser.parse_args(argv)
    try:
        changed = reduce_tree(args.root)
    except ClosureError as error:
        print(f"RELEASE_CLOSURE_REFUSED: {error}", file=sys.stderr)
        return 1
    print(
        "release dependency closure: "
        + ("generated set removed" if changed else "already reduced")
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
