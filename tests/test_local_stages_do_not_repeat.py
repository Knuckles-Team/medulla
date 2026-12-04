"""MEDULLA-CONTRACT-R075.6: a file-scoped hook does not run at both commit and push."""

from __future__ import annotations

from pathlib import Path

import pytest
import yaml

pytestmark = pytest.mark.no_engine

ROOT = Path(__file__).resolve().parents[1]
CONFIG = ROOT / ".config" / "pre-commit.yaml"
# Hooks the row names: their push stage repeated the commit stage on the same files.
DEDUPED = ("ruff-check", "ruff-format", "mypy", "pinned-reference-resolution")


def _hooks(text: str) -> dict[str, dict]:
    config = yaml.safe_load(text)
    default = config.get("default_stages", ["pre-commit"])
    return {
        hook["id"]: {**hook, "stages": hook.get("stages", default)}
        for repo in config["repos"]
        for hook in repo["hooks"]
    }


def _repeats(text: str) -> list[str]:
    """Hook ids that run at both stages and read the files they are handed."""
    return [
        hook_id
        for hook_id, hook in _hooks(text).items()
        if {"pre-commit", "pre-push"} <= set(hook["stages"])
        and hook.get("pass_filenames", True)
        and not hook.get("always_run", False)
    ]


@pytest.mark.spec("MEDULLA-CONTRACT-R075.6")
def test_no_hook_runs_on_the_same_files_at_commit_and_push() -> None:
    repeated = _repeats(CONFIG.read_text(encoding="utf-8"))
    assert not repeated, f"runs at commit and at push on the same files: {repeated}"
    hooks = _hooks(CONFIG.read_text(encoding="utf-8"))
    for hook_id in DEDUPED:
        assert hooks[hook_id]["stages"] == ["pre-commit", "manual"], hook_id


@pytest.mark.spec("MEDULLA-CONTRACT-R075.6")
def test_the_check_names_a_hook_with_both_stages() -> None:
    both = (
        "repos:\n- repo: local\n  hooks:\n"
        "  - id: dup\n    name: dup\n    entry: true\n    language: system\n"
        "    stages: [pre-commit, pre-push, manual]\n"
    )
    assert _repeats(both) == ["dup"]
