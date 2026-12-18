"""Rust wire types and the hand-kept `medulla/generated` mirror must not drift."""

from __future__ import annotations

import subprocess
import sys
from pathlib import Path

import pytest

pytestmark = pytest.mark.no_engine

ROOT = Path(__file__).resolve().parents[1]
CHECK = ROOT / "scripts" / "check_generated_parity.py"


def _run(root: Path) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [sys.executable, str(CHECK), str(root)],
        capture_output=True,
        text=True,
        timeout=300,
        check=False,
    )


def test_generated_python_matches_rust_wire_types() -> None:
    result = _run(ROOT)
    assert result.returncode == 0, result.stdout + result.stderr


def test_gate_fails_on_unexplained_drift(tmp_path: Path) -> None:
    crate = tmp_path / "crates" / "demo" / "src"
    crate.mkdir(parents=True)
    (crate / "lib.rs").write_text(
        "#[derive(Serialize, Deserialize)]\n"
        "pub struct Probe {\n    pub alpha: u32,\n    pub beta: u32,\n}\n"
    )
    generated = tmp_path / "medulla" / "generated"
    generated.mkdir(parents=True)
    (generated / "demo.py").write_text(
        "from pydantic import BaseModel\n\n\nclass Probe(BaseModel):\n    alpha: int\n"
    )
    result = _run(tmp_path)
    assert result.returncode == 1
    assert "DRIFT Probe: missing field beta" in result.stdout
    # Every allowlist entry is stale against a tree that has none of its types.
    assert "STALE" in result.stdout


def test_a_one_variant_externally_tagged_enum_matches_its_single_key_model(
    tmp_path: Path,
) -> None:
    crate = tmp_path / "crates" / "demo" / "src"
    crate.mkdir(parents=True)
    (crate / "lib.rs").write_text(
        "#[derive(Serialize, Deserialize)]\n"
        "pub enum Kind {\n    Fixed { amount: i64 },\n}\n"
    )
    generated = tmp_path / "medulla" / "generated"
    generated.mkdir(parents=True)
    body = "from pydantic import BaseModel\n\n\n"
    (generated / "demo.py").write_text(
        body + "class FixedBody(BaseModel):\n    amount: int\n\n\n"
        "class Kind(BaseModel):\n    Fixed: FixedBody\n"
    )
    assert "DRIFT Kind" not in _run(tmp_path).stdout
    (generated / "demo.py").write_text(
        body + "class FixedBody(BaseModel):\n    amount: int\n\n\n"
        "class Kind(BaseModel):\n    Other: FixedBody\n"
    )
    assert "DRIFT Kind" in _run(tmp_path).stdout


@pytest.mark.spec("MEDULLA-CONTRACT-R005")
def test_a_stubbed_family_of_a_flattened_tagged_enum_fails_the_gate(
    tmp_path: Path,
) -> None:
    crate = tmp_path / "crates" / "demo" / "src"
    crate.mkdir(parents=True)
    (crate / "lib.rs").write_text(
        "#[derive(Serialize, Deserialize)]\n"
        '#[serde(tag = "family", rename_all = "snake_case")]\n'
        "pub enum Op {\n    Delegation(DelegationOp),\n}\n"
        "#[derive(Serialize, Deserialize)]\n"
        '#[serde(tag = "op", rename_all = "snake_case")]\n'
        "pub enum DelegationOp {\n"
        "    Record { request: String },\n"
        "    Revoke { request: String },\n}\n"
    )
    generated = tmp_path / "medulla" / "generated"
    generated.mkdir(parents=True)
    stub = (
        "from typing import Literal\n\nfrom pydantic import BaseModel\n\n\n"
        'class OpDelegation(BaseModel):\n    family: Literal["delegation"]\n\n\n'
        "Op = OpDelegation\n"
    )
    (generated / "demo.py").write_text(stub)
    result = _run(tmp_path)
    assert result.returncode == 1
    assert (
        "DRIFT Op (flattened families): missing model OpDelegationRecord"
        in result.stdout
    )
    assert "missing model OpDelegationRevoke for delegation/revoke" in result.stdout


@pytest.mark.spec("MEDULLA-CONTRACT-R005")
def test_the_delegation_and_policy_identity_ops_validate_as_the_engine_sends_them() -> (
    None
):
    from pydantic import TypeAdapter

    from medulla.generated import models

    params = TypeAdapter(models.MethodIdentityParams)
    record = {
        "family": "delegation",
        "op": "record",
        "request": {
            "work_item_id": "w1",
            "record": {
                "tenant": "t",
                "principal": "p",
                "tool": "",
                "expires_at": 5,
                "kind": "agent_run",
            },
        },
    }
    assert (
        type(params.validate_python({"op": record}).op)
        is models.IdentityOpDelegationRecord
    )
    revoke = {"family": "delegation", "op": "revoke", "request": {"id": "w1"}}
    assert (
        type(params.validate_python({"op": revoke}).op)
        is models.IdentityOpDelegationRevoke
    )
    bundle = {
        "schema_version": 1,
        "bundle_id": "b1",
        "scope": {"graph": {"graph": "g"}},
        "rules": [
            {
                "principal_group": "g",
                "action": "Read",
                "resource_scope": "All",
                "effect": "Allow",
            }
        ],
    }
    assert type(
        params.validate_python(
            {"op": {"family": "policy", "op": "bind", "bundle": bundle}}
        ).op
    ) is (models.IdentityOpPolicyBind)
    unbind = {"family": "policy", "op": "unbind", "scope": "tenant"}
    assert (
        type(params.validate_python({"op": unbind}).op) is models.IdentityOpPolicyUnbind
    )


@pytest.mark.spec("MEDULLA-CONTRACT-R005")
def test_a_method_params_model_that_differs_from_its_variant_fails_the_gate(
    tmp_path: Path,
) -> None:
    method_dir = tmp_path / "crates" / "demo" / "src" / "method"
    method_dir.mkdir(parents=True)
    (method_dir / "method_00.rs").write_text(
        "macro_rules! chunk {\n    () => {\n        step! {\n            own = [\n"
        "    Reinforce {\n        node_id: String,\n        weight: f64,\n    },\n"
        "    Fetch {\n        id: String,\n    },\n"
        "            ]\n        }\n    };\n}\n"
    )
    generated = tmp_path / "medulla" / "generated"
    generated.mkdir(parents=True)
    (generated / "demo.py").write_text(
        "from pydantic import BaseModel\n\n\n"
        "class MethodReinforceParams(BaseModel):\n"
        "    cap: float | None = None\n    node_id: str\n    weight: float\n"
    )
    result = _run(tmp_path)
    assert result.returncode == 1
    assert "DRIFT Method (variant params): Reinforce: extra field cap" in result.stdout
    assert "Fetch: missing model MethodFetchParams" in result.stdout
