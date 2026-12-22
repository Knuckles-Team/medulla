"""Bind the universal read-RLS architecture gate to MEDULLA-DURABLE-KERNEL-R029."""

from __future__ import annotations

import importlib.util
import json
import sys
from pathlib import Path

import pytest

pytestmark = pytest.mark.no_engine

ROOT = Path(__file__).resolve().parents[1]


def _gate_module():
    """Load the gate the same way its direct hook invocation loads it."""

    scripts = str(ROOT / "scripts")
    if scripts not in sys.path:
        sys.path.insert(0, scripts)
    path = ROOT / "scripts" / "check_universal_read_rls.py"
    spec = importlib.util.spec_from_file_location("universal_read_rls_gate", path)
    assert spec and spec.loader
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R029")
def test_universal_read_rls_gate_checks_current_ts_scan_dispatch(
    capsys: pytest.CaptureFixture[str],
) -> None:
    """Run the gate against the current executor and require its success record."""

    _gate_module().main()
    result = json.loads(capsys.readouterr().out)

    assert result["ok"] is True
    assert result["coverage_scope"] == "universal_served_reads"


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R029")
@pytest.mark.parametrize(
    ("before", "after"),
    [
        # A row without properties becomes visible to everybody.
        ("|| (visibility.tagged && visibility.public)", "|| visibility.public"),
        # A row without an owner becomes visible to everybody it does not name.
        (
            "|| self.grants_admit(agent_id, &visibility.grants);",
            "|| !visibility.grants.is_empty();",
        ),
        ("return self.is_system(agent_id)", "return true || self.is_system(agent_id)"),
    ],
    ids=["no properties", "not named", "everybody"],
)
def test_the_gate_refuses_a_wider_rule_for_a_row_without_an_owner(
    monkeypatch: pytest.MonkeyPatch, before: str, after: str
) -> None:
    gate = _gate_module()
    read = gate.read

    def widened(path: str) -> str:
        source = read(path)
        if not path.endswith("isolation/access_policy.rs"):
            return source
        head, rule = source.split("let Some(owner) = visibility.owner.as_deref()", 1)
        assert before in rule
        return (
            head
            + "let Some(owner) = visibility.owner.as_deref()"
            + rule.replace(before, after, 1)
        )

    monkeypatch.setattr(gate, "read", widened)
    with pytest.raises(SystemExit) as refused:
        gate.main()
    assert "default-deny RLS" in str(refused.value)
