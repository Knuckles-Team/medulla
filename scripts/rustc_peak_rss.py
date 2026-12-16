#!/usr/bin/env python3
"""Cargo RUSTC_WRAPPER that records each rustc process's peak resident memory.

MEDULLA-CONTRACT-R074.10: the per-job memory figure of
`.github/actions/cgroup-build-jobs` is measured, not estimated. Cargo runs
`<wrapper> <rustc> <args...>`; this runs rustc unchanged, then appends one
tab-separated line to the file named by `RUSTC_PEAK_RSS_LOG`:
crate name, crate type, opt-level, lto, codegen-units, peak RSS in KiB
(the largest waited descendant, so the link rustc drives is included),
start and end epoch seconds. Without the variable it only runs rustc.
`summarize` prints the heaviest units and the heaviest concurrent sum.
"""

from __future__ import annotations

import os
import resource
import subprocess
import sys
import time


def _flag(args: list[str], prefix: str) -> str:
    for index, arg in enumerate(args):
        if arg == "-C" and index + 1 < len(args) and args[index + 1].startswith(prefix):
            return args[index + 1][len(prefix) :]
        if arg.startswith("-C" + prefix):
            return arg[len("-C" + prefix) :]
    return "-"


def _option(args: list[str], name: str) -> str:
    for index, arg in enumerate(args):
        if arg == name and index + 1 < len(args):
            return args[index + 1]
        if arg.startswith(name + "="):
            return arg[len(name) + 1 :]
    return "-"


def wrap(argv: list[str]) -> int:
    log = os.environ.get("RUSTC_PEAK_RSS_LOG")
    start = time.time()
    code = subprocess.call(argv)
    if log:
        args = argv[1:]
        crate = _option(args, "--crate-name")
        if crate != "-":
            peak_kib = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss
            row = "\t".join(
                (
                    crate,
                    _option(args, "--crate-type"),
                    _flag(args, "opt-level="),
                    _flag(args, "lto="),
                    _flag(args, "codegen-units="),
                    str(peak_kib),
                    f"{start:.0f}",
                    f"{time.time():.0f}",
                )
            )
            with open(log, "a", encoding="utf-8") as handle:
                handle.write(row + "\n")
    return code


def summarize(path: str, top: int = 15) -> int:
    rows = []
    with open(path, encoding="utf-8") as handle:
        for line in handle:
            parts = line.rstrip("\n").split("\t")
            if len(parts) == 8:
                rows.append(
                    (
                        parts[0],
                        parts[1],
                        parts[2],
                        parts[3],
                        parts[4],
                        int(parts[5]),
                        int(parts[6]),
                        int(parts[7]),
                    )
                )
    if not rows:
        print("no rustc rows recorded")
        return 1
    print(f"rustc units: {len(rows)}")
    print("heaviest units (GiB, crate, type, opt, lto, cgu, seconds):")
    for row in sorted(rows, key=lambda r: r[5], reverse=True)[:top]:
        fields = "  ".join((row[0], row[1], row[2], row[3], row[4]))
        print(f"  {row[5] / 1048576:6.2f}  {fields}  {row[7] - row[6]}s")
    events = sorted(
        [(r[6], r[5]) for r in rows] + [(r[7], -r[5]) for r in rows],
        key=lambda e: (e[0], e[1]),
    )
    current = peak = 0
    for _, delta in events:
        current += delta
        peak = max(peak, current)
    print(f"heaviest concurrent sum of unit peaks: {peak / 1048576:.2f} GiB")
    return 0


if __name__ == "__main__":
    if len(sys.argv) >= 3 and sys.argv[1] == "summarize":
        sys.exit(summarize(sys.argv[2]))
    sys.exit(wrap(sys.argv[1:]))
