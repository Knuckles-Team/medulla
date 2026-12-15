# spec: MEDULLA-IDENTITY-R764.1
"""Bound tests for the tenant-isolation model (MEDULLA-IDENTITY-R764.1).

The row's test-spec contract, verbatim: "the theorem checks against the
current model content; a planted cross-tenant read is rejected with
`FORMAL_CHECK_FAILED`."

What is bound here:

* the model file carries the non-interference theorem and its read-side
  lemmas, and the manifest's content hash pins the file as it stands
  (MEDULLA-FORMAL-VERIFICATION-R001.3);
* the committed isolation cells recompute deterministically from the
  generator's secured-read mirror, and no cell's visible set names a
  foreign tenant's graph -- the committed evidence of the theorem;
* the write cells recompute deterministically against the write rule;
* the drift gate: regenerating from the current Rust reproduces the
  committed models byte-identically, and tampering is detected;
* refusal behaviour: a planted cross-tenant visible expectation and a
  planted foreign-graph write expectation are refused with
  `FORMAL_CHECK_FAILED`.

The Rust-side binding tests (real `tenancy.rs` output against these cells)
live in
`crates/medulla-identity-core-types-relations/tests/formal_isolation_binding.rs`;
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
MODEL_PATH = ROOT / "formal" / "models" / "identity_isolation.lean"

TOOLCHAIN_PIN = "leanprover/lean4:v4.37.0-rc2"

pytestmark = [
    pytest.mark.spec("MEDULLA-IDENTITY-R764.1"),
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


def test_one_tenant_cannot_see_another(built: ex.BuildResult) -> None:
    """The required bound test: the theorem is checked against the current
    model content, and a planted cross-tenant read is refused."""
    text = MODEL_PATH.read_text()
    assert "theorem eid_tenant_non_interference" in text
    assert "theorem read_never_returns_foreign_graph" in text
    assert "theorem read_returns_only_accessible_graphs" in text
    assert "theorem applyWrite_lands_in_own_graph" in text
    assert "theorem applyWrite_refuses_foreign_graph" in text

    manifest = read_manifest()
    assert manifest["row"] == "MEDULLA-IDENTITY-R764"
    assert (
        manifest["formal"]["eid/tenant_non_interference"]
        == "Formal.Isolation.eid_tenant_non_interference"
    )
    assert manifest["toolchain"] == TOOLCHAIN_PIN
    assert manifest["models"]["formal/models/identity_isolation.lean"] == (
        sha256_file(MODEL_PATH)
    )

    # The committed cells are the theorem's evidence: every cell's visible
    # set is exactly the reader's own graph, its sharing ancestors' graphs
    # and the commons -- never a graph the reader cannot access.
    for cell in built.isolation_cells:
        visible = ex.visible_ids(
            cell.links, cell.shared, cell.held, cell.store, cell.reader
        )
        assert visible == cell.expected_visible, cell.name
        accessible = set(ex.accessible_graphs(cell.links, cell.shared, cell.reader))
        inaccessible_ids = {
            node["id"] for node in cell.store if node["graph"] not in accessible
        }
        assert not (inaccessible_ids & set(visible)), cell.name

    # A planted cross-tenant read is refused.
    planted = ex.IsolationCell(
        name="planted-cross-tenant-read",
        links=[],
        shared=[],
        reader="acme",
        held=[],
        store=[ex._node("foreign", "tenant__other", None)],
        expected_visible=["foreign"],
    )
    with pytest.raises(ex.RefusalError) as refusal:
        ex.validate_isolation_cells([planted])
    assert refusal.value.code == ex.REFUSAL
    assert "planted-cross-tenant-read" in str(refusal.value)


def test_isolation_cells_recompute_deterministically(
    built: ex.BuildResult,
) -> None:
    manifest = read_manifest()
    committed = manifest["isolation_cells"]
    recomputed = [
        {
            "name": cell.name,
            "links": [list(link) for link in cell.links],
            "shared": cell.shared,
            "reader": cell.reader,
            "held": cell.held,
            "store": cell.store,
            "expected_visible": cell.expected_visible,
        }
        for cell in built.isolation_cells
    ]
    assert committed == recomputed


def test_write_cells_recompute_and_refuse_a_foreign_append(
    built: ex.BuildResult,
) -> None:
    manifest = read_manifest()
    assert manifest["write_cells"] == [
        {
            "name": cell.name,
            "writer": cell.writer,
            "node": cell.node,
            "expected_appended": cell.expected_appended,
        }
        for cell in built.write_cells
    ]
    for cell in built.write_cells:
        assert ex.write_appends(cell.writer, cell.node) == cell.expected_appended

    planted = ex.WriteCell(
        name="planted-foreign-append",
        writer="acme",
        node=ex._node("n", "tenant__other", None),
        expected_appended=True,
    )
    with pytest.raises(ex.RefusalError) as refusal:
        ex.validate_write_cells([planted])
    assert refusal.value.code == ex.REFUSAL


def test_hand_checked_cells_from_the_declared_rust() -> None:
    """Cells hand-checked against `tenancy.rs`: the commons is read last,
    a shared ancestor's graph is readable nearest first, an unshared
    ancestor's graph is not."""
    # private read: own graph + commons, no ancestor.
    assert ex.accessible_graphs([], [], "acme") == [
        "tenant__acme",
        "__commons__",
    ]
    # shared ancestor: own, ancestor, commons.
    assert ex.accessible_graphs([("acme", "root")], ["root"], "acme") == [
        "tenant__acme",
        "tenant__root",
        "__commons__",
    ]
    # unshared ancestor: own + commons only.
    assert ex.accessible_graphs([("acme", "root")], [], "acme") == [
        "tenant__acme",
        "__commons__",
    ]
    # the marking filter: an unheld marking is not visible.
    store = [
        ex._node("plain", "tenant__acme", None),
        ex._node("held", "tenant__acme", "secret"),
        ex._node("unheld", "tenant__acme", "other"),
    ]
    assert ex.visible_ids([], [], ["secret"], store, "acme") == ["plain", "held"]


def test_tenancy_interface_constants_match_the_source() -> None:
    ex.check_tenancy_interface(ROOT)
    manifest = read_manifest()
    assert manifest["tenancy_interface"] == {
        "tenant_graph_prefix": ex.TENANT_GRAPH_PREFIX,
        "commons_graph": ex.COMMONS_GRAPH,
    }
    assert manifest["tenancy_refusals"] == [
        {"case": "self-parent", "code": "TENANT_PARENT_CYCLE"},
        {"case": "cycle-link", "code": "TENANT_PARENT_CYCLE"},
        {"case": "invalid-identifier", "code": "INVALID_IDENTIFIER"},
    ]


def test_committed_models_reproduce_byte_identically() -> None:
    """The drift gate: regenerating from the current Rust reproduces the
    committed models and manifest by content hash."""
    assert ex.main(["--check"]) == 0
