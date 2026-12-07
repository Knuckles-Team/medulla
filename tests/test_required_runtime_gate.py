"""A pull request executes the required runtime manifest (R011.3)."""

from __future__ import annotations

import re
from pathlib import Path

import pytest
import tomllib
import yaml

pytestmark = pytest.mark.no_engine

ROOT = Path(__file__).resolve().parents[1]
WORKFLOW = ROOT / ".github" / "workflows" / "ci.yml"
MANIFEST = ROOT / ".config" / "required-runtime.toml"
EXAMPLE = (
    ROOT / "crates" / "medulla-source-types" / "examples" / "print_required_manifest.rs"
)
MANIFEST_SOURCE = (
    ROOT / "crates" / "medulla-source-types" / "src" / "pre_merge_test_module.rs"
)
GATE = "Knuckles-Team/pipelines/.github/workflows/required-runtime.yml@main"

# One declaration tuple of required_test_modules(): category, crate, filter, features.
_DECLARATION = re.compile(
    r"""\(\s*(Raft|Backup|Persistence)\s*,\s*"([^"]+)"\s*,\s*"([^"]+)"\s*,\s*&\[(.*?)\]\[\.\.\]\s*,?\s*\)""",
    re.DOTALL,
)


def _doc() -> dict:
    return yaml.safe_load(WORKFLOW.read_text(encoding="utf-8"))


def _declared() -> list[tuple[str, str, str, list[str]]]:
    """The ``(category, crate, filter, features)`` tuples the declaration holds."""
    source = MANIFEST_SOURCE.read_text(encoding="utf-8")
    array = source.split("pub fn required_test_modules()", 1)[1].split(
        ".into_iter()", 1
    )[0]
    return [
        (category, crate_name, test_filter, re.findall(r'"([^"]+)"', features))
        for category, crate_name, test_filter, features in _DECLARATION.findall(array)
    ]


def _committed() -> list[dict]:
    """The ``[[entry]]`` tables of the committed manifest, in declaration order."""
    document = tomllib.loads(MANIFEST.read_text(encoding="utf-8"))
    entries = document["entry"]
    assert isinstance(entries, list) and entries
    return entries


# spec: MEDULLA-DURABLE-KERNEL-R011.3
def test_pull_request_executes_required_categories() -> None:
    doc = _doc()
    triggers = doc[True] if True in doc else doc["on"]
    assert "pull_request" in triggers
    jobs = doc["jobs"]

    # The printer job is gone: the shared gate reads the committed rendering
    # from the checkout, so no job prints a manifest for it anymore.
    assert "required-runtime-manifest" not in jobs

    # The required job is the shared gate: a reusable call that adds no shell
    # logic, pointed at the committed manifest inside this repository.
    gate = jobs["required-runtime"]
    assert gate["uses"] == GATE
    assert gate["if"] == "github.event_name == 'pull_request'"
    assert "needs" not in gate
    assert gate["with"] == {"manifest": ".config/required-runtime.toml"}
    assert "steps" not in gate and "run" not in gate

    # The committed manifest is exactly the declaration, rendered for the
    # gate's schema: one [[entry]] per module, keys crate, filter, features.
    declared = _declared()
    assert sorted(category for category, _, _, _ in declared) == [
        "Backup",
        "Persistence",
        "Raft",
    ]
    entries = _committed()
    assert len(entries) == len(declared)
    for entry, (_, crate_name, test_filter, features) in zip(
        entries, declared, strict=True
    ):
        assert set(entry) == {"crate", "filter", "features"}
        assert entry["crate"] == crate_name
        assert entry["filter"] == test_filter
        assert list(entry["features"]) == features

    # The example still renders the same declaration as JSON for inspection.
    example = EXAMPLE.read_text(encoding="utf-8")
    assert "required_test_modules()" in example
    assert "println!" in example


# spec: MEDULLA-DURABLE-KERNEL-R011.3
def test_failed_or_empty_category_blocks_acceptance() -> None:
    jobs = _doc()["jobs"]
    job = jobs["required-runtime"]
    # Nothing may mask a failure: no continue-on-error and no `|| true`.
    assert "continue-on-error" not in job
    assert "continue-on-error" not in str(job.get("steps", []))
    assert "|| true" not in str(job)
    assert "required-runtime-manifest" not in str(job)
    # An empty selection is refused at the source: a filter that selects no test.
    source = MANIFEST_SOURCE.read_text(encoding="utf-8")
    assert "EmptyTestSelection" in source
    assert "fn validate_selection" in source
    # A declaration the gate cannot select is refused before it is rendered.
    example = EXAMPLE.read_text(encoding="utf-8")
    assert "cargo_test_args()" in example and "panic!" in example
