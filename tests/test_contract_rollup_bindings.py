"""The rollup parent binds through its children, each individually marked.

MEDULLA-CONTRACT-R076 ("tests never mutate the process environment: engine
configuration is injected at composition") is a rollup: the spec standard
covers a rollup parent by its child rows, and the row's own Test cell reads
"rollup of its children". This test keeps that coverage honest: it reads the
rollup row's ``Children:`` list out of the requirements and asserts every
child id carries its own bound-test marker somewhere in the tree — a
``mark.spec(...)`` call or a ``// spec:`` / ``# spec:`` comment line. The
test itself carries the bare MEDULLA-CONTRACT-R076 marker, so the rollup id
is bound through the same mechanism the gate uses for behaviour rows.
"""

from __future__ import annotations

import os
import re
import subprocess
from pathlib import Path

import pytest

pytestmark = pytest.mark.no_engine

ROOT = Path(__file__).resolve().parents[1]
ROLLUP = "MEDULLA-CONTRACT-R076"
FAMILY = ROLLUP[: ROLLUP.rindex("-R")]
_REQUIREMENTS = (
    ROOT / "specs" / "public-engine-contract-and-release" / "requirements.md"
)
# The gate's own bound-test line pattern: a marker call or a spec: comment.
_MARKER_LINE_RE = re.compile(r"mark\.spec\(|//[ \t]*spec:|#[ \t]*spec:")
_ROLLUP_ID_RE = re.compile(re.escape(ROLLUP) + r"(?:\.\d+)*")
_CHILD_TOKEN_RE = re.compile(r"[A-Z][A-Z0-9]*(?:\.\d+)+")
# Build artifacts a git listing never carries; the filesystem fallback of a
# source extract prunes the same names.
_SCAN_PRUNE = frozenset(
    {
        ".git",
        ".mypy_cache",
        ".pytest_cache",
        ".ruff_cache",
        ".venv",
        "__pycache__",
        "node_modules",
        "target",
        "venv",
    }
)


def _in_git_worktree() -> bool:
    """True when git resolves this checkout; a source extract cannot."""
    return (
        subprocess.run(
            ["git", "rev-parse", "--git-dir"], cwd=ROOT, capture_output=True
        ).returncode
        == 0
    )


def _marker_lines_in_tree() -> list[str]:
    """The lines of the tree carrying a bound-test marker (one git grep).

    A `git archive` extract carries no repository, so git grep exits 128
    there; walk the same tree on the filesystem instead. Binary files are
    skipped, exactly as ``git grep -I`` skips them, so both modes judge the
    same text.
    """
    if _in_git_worktree():
        run = subprocess.run(
            ["git", "grep", "-n", "-I", "-E", _MARKER_LINE_RE.pattern],
            cwd=ROOT,
            capture_output=True,
            text=True,
            check=False,
            timeout=300,
        )
        assert run.returncode in (0, 1), f"git grep failed: {run.stderr[:400]}"
        return run.stdout.splitlines()

    lines: list[str] = []
    for dirpath, dirnames, filenames in os.walk(ROOT):
        dirnames[:] = sorted(name for name in dirnames if name not in _SCAN_PRUNE)
        for name in filenames:
            content = (Path(dirpath) / name).read_bytes()
            if b"\0" in content:
                continue
            text = content.decode("utf-8", errors="replace")
            lines.extend(
                line for line in text.splitlines() if _MARKER_LINE_RE.search(line)
            )
    return lines


def _bound_ids_in_tree() -> set[str]:
    """Every requirement id on a bound-test line of the tree."""
    found: set[str] = set()
    for line in _marker_lines_in_tree():
        found.update(_ROLLUP_ID_RE.findall(line))
    return found


def _rollup_children() -> list[str]:
    """The child ids the rollup row itself names in its ``Children:`` field."""
    requirements = _REQUIREMENTS.read_text(encoding="utf-8")
    row = next(
        (ln for ln in requirements.splitlines() if ln.startswith(f"| `{ROLLUP}` |")),
        None,
    )
    assert row is not None, "the rollup row is gone from requirements.md"
    field = re.search(r"Children:\s*([^|]+)", row)
    assert field is not None, "the rollup row names no Children list"
    tokens = _CHILD_TOKEN_RE.findall(field.group(1))
    assert tokens, f"the Children list is empty: {field.group(1).strip()!r}"
    return [t if t.startswith("MEDULLA-") else f"{FAMILY}-{t}" for t in tokens]


# spec: MEDULLA-CONTRACT-R076
@pytest.mark.spec("MEDULLA-CONTRACT-R076")
def test_rollup_children_are_individually_bound() -> None:
    """Every child of the rollup carries its own bound test; the rollup rides them."""
    children = _rollup_children()
    bound = _bound_ids_in_tree()
    missing = [child for child in children if child not in bound]
    assert not missing, (
        f"rollup children without their own bound test: {', '.join(missing)}; "
        "each child needs a mark.spec call or a // spec: / # spec: line"
    )
    assert ROLLUP in bound, "the rollup id itself is unbound"
