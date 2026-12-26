"""Tests have a layer of their own after the crates that ship (R085.5)."""

from __future__ import annotations

import importlib.util
from pathlib import Path

import pytest

pytestmark = [pytest.mark.no_engine, pytest.mark.spec("MEDULLA-CONTRACT-R085.5")]
ROOT = Path(__file__).resolve().parents[1]
_SPEC = importlib.util.spec_from_file_location(
    "check_crate_graph", ROOT / "scripts" / "check_crate_graph.py"
)
assert _SPEC is not None and _SPEC.loader is not None
check_crate_graph = importlib.util.module_from_spec(_SPEC)
_SPEC.loader.exec_module(check_crate_graph)


def _policy(root: Path, **layers: list[str]) -> list[str]:
    head = "[[tool.pipelines_hooks.coupling.cargo_layers]]\n"
    text = "".join(
        f"{head}name = {name!r}\nunits = {units!r}\n" for name, units in layers.items()
    )
    (root / "pyproject.toml").write_text(text, encoding="utf-8")
    return check_crate_graph.test_layer_findings(root)


def test_every_test_crate_sits_in_the_tests_layer_and_no_shipped_crate_uses_it() -> (
    None
):
    """The layer order refuses a dependency on a later layer, so on every test crate."""
    assert check_crate_graph.test_layer_findings(ROOT) == []
    assert check_crate_graph.layer_findings(ROOT) == []
    order = [
        layer["name"]
        for layer in check_crate_graph.tomllib.loads(
            (ROOT / "pyproject.toml").read_text(encoding="utf-8")
        )["tool"]["pipelines_hooks"]["coupling"]["cargo_layers"]
    ]
    assert order[-2:] == ["tests", "tools"]


def test_a_test_crate_in_another_layer_fails_with_its_code(tmp_path: Path) -> None:
    held = _policy(tmp_path, engine=["a-engine"], tests=["a-engine-tests"])
    assert held == []
    beside = _policy(tmp_path, engine=["a-engine", "a-engine-tests"], tests=[])
    assert beside == ["CRATE_TEST_LAYER: a-engine-tests sits in the layer engine"]
    code = _policy(tmp_path, engine=[], tests=["a-engine"])
    assert code == ["CRATE_TEST_LAYER: a-engine sits in the layer tests"]
