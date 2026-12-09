"""MEDULLA-CONTRACT-R079.2/.3/.4: the compiler-cache doc carries the policy once."""

from __future__ import annotations

import re
from pathlib import Path

import pytest

pytestmark = pytest.mark.no_engine

ROOT = Path(__file__).resolve().parents[1]
DOC = ROOT / "docs/development/compiler-cache.md"
SCRIPT = ROOT / "scripts/sccache_env.sh"
RESEARCH = ROOT / "specs/public-engine-contract-and-release/research.md"


def _doc() -> str:
    return DOC.read_text()


@pytest.mark.spec("MEDULLA-CONTRACT-R079.2")
def test_the_doc_names_the_real_script_and_the_ceiling_is_always_set() -> None:
    doc = _doc()
    assert "scripts/sccache_env.sh" in doc
    assert SCRIPT.exists()
    # Every host class carries an explicit size rule.
    for class_row in ("laptop / dev device", "mid workstation", "build server"):
        row = next(
            line
            for line in doc.splitlines()
            if line.startswith("|") and class_row in line
        )
        assert "default" in row or "GiB" in row, class_row
    # The ceiling is never left unset, so eviction is always the bound.
    assert "The ceiling is always set" in doc
    assert "SCCACHE_CACHE_SIZE" in doc


@pytest.mark.spec("MEDULLA-CONTRACT-R079.3")
def test_the_decision_and_the_opt_in_backend_are_written_once() -> None:
    doc = _doc()
    research = RESEARCH.read_text()
    # The decision is written once: the research section of the owning spec.
    assert "Compiler cache scale-up" in research
    section = research.split("## Decision: Compiler cache scale-up", 1)[1]
    assert "SCCACHE_REDIS" in section and "SCCACHE_BUCKET" in section
    # The doc and the research agree: opt-in by env, local ceiling bounds every host.
    assert "SCCACHE_REDIS" in doc and "SCCACHE_BUCKET" in doc
    assert "opt-in" in doc
    assert "the local ceiling always bounds any local staging" in doc
    assert "the local ceiling always bounds any local staging" in section


@pytest.mark.spec("MEDULLA-CONTRACT-R079.4")
def test_the_lean_recipe_names_real_scripts_and_the_test_threads_flag() -> None:
    doc = _doc()
    recipe = doc.split("## Lean build on a modest device", 1)[1]
    assert "scripts/cargo_jobs.sh" in recipe
    assert "CARGO_BUILD_JOBS" in recipe
    assert "CARGO_INCREMENTAL=0" in recipe
    assert "--test-threads=4" in recipe
    assert "scripts/sccache_env.sh" in recipe
    # Every scripts/ path the doc prints exists.
    for script in sorted(
        set(re.findall(r"scripts/[A-Za-z0-9_]+(?:\.[A-Za-z0-9_]+)?", doc))
    ):
        assert (ROOT / script).exists(), script
