#!/usr/bin/env python3
"""MEDULLA-CONTRACT-R074.2: fail when a workspace unit compiles over the budget.

Reads the `UNIT_DATA` block of a `cargo build --timings` report and reports every
workspace unit whose own duration exceeds `BUDGET_SECONDS`. The report is produced by
the shared validator, so the measurement is taken on its host with a warm dependency
cache; pre-commit does not run this script.

Usage: check_compile_budget.py <cargo-timing.html> [--prefix medulla-]
Exit status 0 when every workspace unit is within budget.
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path

BUDGET_SECONDS = 60.0
UNIT_DATA = re.compile(r"const UNIT_DATA = (\[.*?\]);\s*$", re.DOTALL | re.MULTILINE)


def over_budget(report: str, prefix: str = "medulla-") -> list[tuple[str, float]]:
    """The workspace units above the budget, slowest first."""
    found = UNIT_DATA.search(report)
    if found is None:
        raise ValueError("the report has no UNIT_DATA block")
    units = json.loads(found.group(1))
    over = [
        (f"{u['name']} {u.get('target', '')}".strip(), float(u["duration"]))
        for u in units
        if str(u["name"]).startswith(prefix) and float(u["duration"]) > BUDGET_SECONDS
    ]
    return sorted(over, key=lambda unit: -unit[1])


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("report", type=Path)
    parser.add_argument("--prefix", default="medulla-")
    args = parser.parse_args(argv)
    over = over_budget(args.report.read_text(encoding="utf-8"), args.prefix)
    for name, seconds in over:
        print(f"COMPILE_OVER_BUDGET: {name}: {seconds:.0f}s > {BUDGET_SECONDS:.0f}s")
    return 1 if over else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
