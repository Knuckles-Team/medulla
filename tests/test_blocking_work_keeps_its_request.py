"""Blocking work keeps the request it belongs to (MEDULLA-IDENTITY-R760.29).

`dispatch_support::spawn_blocking` hands the scope of the running request, and its
clock, to the thread that does the work. A plain `tokio::task::spawn_blocking` leaves
both behind, and a store refuses what such work writes.
"""

from __future__ import annotations

import re
from pathlib import Path

_ROOT = Path(__file__).resolve().parent.parent
_PLAIN = re.compile(r"\btask::(?:spawn_blocking\b|\{[^}]*\bspawn_blocking\b)")
# The helper itself, and the crates below it. The stores are asked before their own
# threads start; the others write nothing that a request owns.
_BELOW = (
    "crates/medulla-kernel/",
    "crates/medulla-observe/",
    "crates/medulla-persistence",
    "crates/medulla-raft",
    "crates/medulla-sql/src/sql/spill.rs",
    "crates/medulla-storage",
    "crates/medulla-store",
)

# Tests and what only they build.
_TESTS = re.compile(r"(?:^|[/_-])(?:tests?|harness)(?:/|\.rs$|_[^/]*/)")


def _plain_calls() -> set[str]:
    found = set()
    for root in ("src", "crates"):
        for path in (_ROOT / root).rglob("*.rs"):
            name = path.relative_to(_ROOT).as_posix()
            if _TESTS.search(name):
                continue
            if _PLAIN.search(path.read_text(encoding="utf-8")):
                found.add(name)
    return found


# spec: MEDULLA-IDENTITY-R760.29
def test_blocking_work_starts_through_the_helper_that_hands_the_request_over() -> None:
    calls = _plain_calls()
    assert "crates/medulla-kernel/src/kernel/dispatch_support.rs" in calls
    assert sorted(path for path in calls if not path.startswith(_BELOW)) == []
