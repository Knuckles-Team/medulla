"""MEDULLA-CONTRACT-R074.2: the compile budget script reads a cargo timings report."""

from __future__ import annotations

import importlib.util
import json
from pathlib import Path

import pytest

pytestmark = pytest.mark.no_engine

SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "check_compile_budget.py"


def _load():
    spec = importlib.util.spec_from_file_location("check_compile_budget", SCRIPT)
    assert spec and spec.loader
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def _report(*units: tuple[str, float]) -> str:
    data = [{"name": n, "target": "", "duration": d} for n, d in units]
    return f"<script>\nconst UNIT_DATA = {json.dumps(data)};\n</script>\n"


# spec: MEDULLA-CONTRACT-R074.2
def test_a_unit_over_sixty_seconds_fails_and_sixty_passes() -> None:
    budget = _load()
    slow = _report(("medulla-store", 61.0), ("serde", 300.0), ("medulla-kernel", 12.0))
    assert budget.over_budget(slow) == [("medulla-store", 61.0)]
    exact = _report(("medulla-store", 60.0), ("serde", 300.0))
    assert budget.over_budget(exact) == []
