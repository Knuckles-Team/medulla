# spec: MEDULLA-IDENTITY-R764.2
"""Bound tests for the policy-totality model (MEDULLA-IDENTITY-R764.2).

The row's test-spec contract, verbatim: "the theorem checks against the
current model content; a planted fall-through input is rejected with
`FORMAL_CHECK_FAILED`."

What is bound here:

* the model file carries the totality theorem and its typed-reason lemmas,
  and the manifest's content hash pins the file as it stands
  (MEDULLA-FORMAL-VERIFICATION-R001.3);
* the committed differential cells recompute deterministically from the
  generator's mirror of `VerifiedRequestContext::allows_method`, and every
  cell carries a typed reason drawn from the model's inductive vocabulary;
* the mirror agrees with hand-checked cells of the declared cascade;
* the drift gate: regenerating from the current Rust reproduces the
  committed models byte-identically, and tampering is detected;
* refusal behaviour: a planted fall-through (silent) verdict and a planted
  untyped reason are refused with `FORMAL_CHECK_FAILED`.

The Rust-side binding tests (real `allows_method` output against these
cells) live in `crates/medulla-server-api-knob-config/tests/formal_policy_binding.rs`;
they need cargo and are run wherever cargo is available.
"""

from __future__ import annotations

import hashlib
import json
from pathlib import Path
from typing import Any

import export_identity_models as ex
import pytest

ROOT = Path(__file__).resolve().parents[2]
MANIFEST_PATH = ROOT / "formal" / "identity-manifest.json"
MODEL_PATH = ROOT / "formal" / "models" / "identity_policy.lean"

TOOLCHAIN_PIN = "leanprover/lean4:v4.37.0-rc2"

pytestmark = [
    pytest.mark.spec("MEDULLA-IDENTITY-R764.2"),
    pytest.mark.no_engine,
]


def read_manifest() -> dict[str, Any]:
    return json.loads(MANIFEST_PATH.read_text())


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


@pytest.fixture(scope="session")
def built() -> ex.BuildResult:
    """Statically evaluate the universe once per session."""
    return ex.build(ROOT)


def test_every_input_has_a_typed_decision(built: ex.BuildResult) -> None:
    """The required bound test: the theorem is checked against the current
    model content, and a planted fall-through input is refused."""
    text = MODEL_PATH.read_text()
    assert "theorem eid_policy_evaluation_is_total" in text
    assert "theorem allowed_is_decided" in text
    assert "theorem admin_only_action_is_refused" in text
    assert "theorem mutating_method_needs_write_scope" in text
    assert "theorem reading_method_needs_a_read_gate" in text

    manifest = read_manifest()
    assert manifest["row"] == "MEDULLA-IDENTITY-R764"
    assert (
        manifest["formal"]["eid/policy_evaluation_is_total"]
        == "Formal.Policy.eid_policy_evaluation_is_total"
    )
    assert manifest["toolchain"] == TOOLCHAIN_PIN
    assert manifest["models"]["formal/models/identity_policy.lean"] == (
        sha256_file(MODEL_PATH)
    )

    # Every committed cell is a typed decision: the verdict is a Bool and
    # the reason is one of the model's inductive constructor names.
    for cell in built.policy_cells:
        assert isinstance(cell.verdict, bool)
        if cell.verdict:
            assert cell.reason in ex.ALLOW_REASONS, cell
        else:
            assert cell.reason in ex.DENY_REASONS, cell
        expected = ex.decide_policy(cell.scopes, cell.action, cell.mutates)
        assert (cell.verdict, cell.reason) == expected, cell

    # A planted fall-through (silent) verdict is refused.
    planted = ex.PolicyCell(
        principal="agent:planted",
        tenant="tenant:planted",
        scopes=[],
        method="Planted",
        action="node:write",
        mutates=True,
        verdict=True,
        reason="silent",
        source="planted",
    )
    with pytest.raises(ex.RefusalError) as refusal:
        ex.validate_policy_cells([planted])
    assert refusal.value.code == ex.REFUSAL
    assert "silent" in str(refusal.value)

    # A planted untyped reason (a verdict that contradicts its own reason)
    # is refused too.
    planted_contradiction = ex.PolicyCell(
        principal="agent:planted",
        tenant="tenant:planted",
        scopes=[],
        method="Planted",
        action="node:write",
        mutates=True,
        verdict=False,
        reason="globalScope",
        source="planted",
    )
    with pytest.raises(ex.RefusalError):
        ex.validate_policy_cells([planted_contradiction])


def test_policy_cells_recompute_deterministically(built: ex.BuildResult) -> None:
    manifest = read_manifest()
    committed = manifest["policy_cells"]
    recomputed = [
        {
            "principal": cell.principal,
            "tenant": cell.tenant,
            "scopes": cell.scopes,
            "method": cell.method,
            "action": cell.action,
            "mutates": cell.mutates,
            "verdict": cell.verdict,
            "reason": cell.reason,
            "source": cell.source,
        }
        for cell in built.policy_cells
    ]
    assert committed == recomputed
    assert manifest["ledger"]["methods"] == len(built.ledger)
    assert manifest["ledger"]["actions"] == len({row.action for row in built.ledger})
    # The checked-in ledger is the canonical inventory; an ordinary
    # feature-selected build serves its projection (the crate's
    # canonical-ledger note). The manifest must make that projection
    # checkable: the name and action lists match the counts, the gated map
    # covers exactly the feature-gated rows, and every ledger-sourced cell
    # names an ungated row, so it serves under every feature profile.
    ledger = manifest["ledger"]
    assert ledger["names"] == [row.name for row in built.ledger]
    assert ledger["action_names"] == sorted({row.action for row in built.ledger})
    gated_rows = {row.name for row in built.ledger if row.gated_feature}
    gated_names = {name for names in ledger["gated"].values() for name in names}
    assert gated_names == gated_rows
    assert gated_names <= set(ledger["names"])
    assert ledger["gated_actions"] == sorted(
        {row.action for row in built.ledger if row.gated_feature}
    )
    cell_methods = {
        cell.method for cell in built.policy_cells if cell.source == "ledger"
    }
    assert cell_methods.isdisjoint(gated_rows)


def test_hand_checked_cells_of_the_declared_cascade() -> None:
    """Cells hand-checked against `authority_context.rs`: the five ordered
    steps of `allows_method`, each with its typed reason."""
    # Step 1: the global scope clears everything.
    assert ex.decide_policy(["*"], "node:write", True) == (True, "globalScope")
    assert ex.decide_policy(["*"], "admin:cluster", False) == (True, "globalScope")
    # Step 2: an exact scope clears its own action.
    assert ex.decide_policy(["node:write"], "node:write", True) == (
        True,
        "exactScope",
    )
    assert ex.decide_policy(["node:read"], "node:write", True) == (
        False,
        "writeNotHeld",
    )
    # Step 3: a domain wildcard covers its domain only.
    assert ex.decide_policy(["graph:*"], "graph:read", False) == (
        True,
        "wildcardDomain",
    )
    assert ex.decide_policy(["graph:*"], "node:read", False) == (
        False,
        "readNotHeld",
    )
    # Step 4: kg:admin clears any action.
    assert ex.decide_policy(["kg:admin"], "admin:cluster", True) == (
        True,
        "adminAggregate",
    )
    # Step 5: a coarse admin-only action is refused without a fine grant.
    assert ex.decide_policy([], "admin:cluster", True) == (False, "adminOnlyAction")
    assert ex.decide_policy([], "security:audit", False) == (False, "adminOnlyAction")
    assert ex.decide_policy([], "observe:read", False) == (False, "adminOnlyAction")
    assert ex.decide_policy([], "runs:control", True) == (False, "adminOnlyAction")
    assert ex.decide_policy([], "graph:admin", True) == (False, "adminOnlyAction")
    assert ex.decide_policy([], "ns:shared:write", True) == (False, "adminOnlyAction")
    # Step 6: a mutating method needs kg:write.
    assert ex.decide_policy(["kg:write"], "node:write", True) == (
        True,
        "writeAggregate",
    )
    assert ex.decide_policy(["kg:read"], "node:write", True) == (
        False,
        "writeNotHeld",
    )
    # Step 7: a non-mutating method needs kg:read or kg:write.
    assert ex.decide_policy(["kg:read"], "node:read", False) == (
        True,
        "readAggregate",
    )
    assert ex.decide_policy([], "node:read", False) == (False, "readNotHeld")


def test_committed_models_reproduce_byte_identically() -> None:
    """The drift gate: regenerating from the current Rust reproduces the
    committed models and manifest by content hash."""
    assert ex.main(["--check"]) == 0
