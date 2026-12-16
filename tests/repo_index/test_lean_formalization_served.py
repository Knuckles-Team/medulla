"""Served Lean 4 formalization acceptance scenario: MEDULLA-REPO-INGEST-R012.3.

A small Lean 4 formalization corpus — a fixture standing in for the row's
declared open-license formalization corpus — indexes under the same
one-for-one verdict discipline as every other grammar (R012.1/.2). The
provision -> formalizing-declaration mapping is DECLARED DATA: the connector
pack declares the typed-binding mapping and `SourceIngest` carries the
manifest's records as typed nodes; nothing is silently inferred.

The test answers the two phase-1 query shapes through served reads:
  * which theorem formalizes a provision (provision path -> formalizing
    declaration through the declared binding, then the declaration's own
    `kind_detail`);
  * what a declaration depends on (its file's import and the dependency
    closure the index resolved).

And it holds the phase-1 line on assumptions: NO axiom-level answer is
fabricated for a proof's assumptions. The graph holds the proof's digest and
span and nothing else about it; axiom analysis belongs to the design-gated
verification-artifacts family, and a phase-1 answer never invents an axiom
list (R007 rule 5: a sorry receipt travels as a receipt, standing unproven).

The refusal half, on the surface's own stable codes: a binding batch whose
mapping reference names a mapping the pack never declared is refused WHOLE
with `UNKNOWN_MAPPING_REFERENCE` — it never half-binds. (A binding whose
mapping resolves but whose named declaration is absent from the code graph
is not refused by any phase-1 surface — `SourceIngest` stores declared data
without cross-surface validation; the dangling reference stays visible to a
query rather than being half-bound away. Reported as a spec deviation.)
"""

from __future__ import annotations

import asyncio
import copy
import json
import os
import sys
import uuid
from pathlib import Path
from typing import Any

import pytest
from conftest import request_context
from pydantic import TypeAdapter

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "typed_packs"))
from ontology_pack_support import connect, import_entries
from test_repository_enrich_served import _scope

from medulla import ConnectorPackEntryContent
from medulla.client import EngineResponseError, MedullaClient
from medulla.generated.connector_pack import (
    PackAnnotations,
    PackEntryKind,
)
from medulla.generated.index_repository import IndexFileVerdict
from medulla.generated.source_ingestion import (
    SourceIngestionDisposition,
    SourceIngestionOutcome,
    SourceIngestionReceipt,
)

# The fixture corpus: one module of shared basics, one formalizing a statute
# provision and importing the basics — an in-batch import that binds, so the
# dependency closure has something to answer.
CORPUS: list[tuple[str, bytes]] = [
    ("Legal/Basic.lean", b"theorem base_thm : 0 = 0 := by\n  simp\n"),
    (
        "Legal/Statutes.lean",
        b"import Legal.Basic\n"
        b"\n"
        b"def statute_threshold : Nat := 42\n"
        b"\n"
        b"theorem title_1_section_1 (n : Nat) : n + 0 = n := by\n  simp\n",
    ),
]

PROVISION = "USCode.Title1.Section1"
DECLARATION = "title_1_section_1"


def _declaration(connector: str) -> ConnectorPackEntryContent:
    """The pack declares the typed binding: provision path, formalizing
    declaration, license — the manifest's record shape, as declared data."""
    body = {
        "connector": connector,
        "schema_mappings": {
            "provision_binding": {
                "fields": {
                    "id": "identifier",
                    "provision": "provision_path",
                    "declaration": "formalizing_declaration",
                    "license": "license",
                },
                "ontology_class": "ProvisionBinding",
            }
        },
        "sources": [],
    }
    return ConnectorPackEntryContent(
        kind=PackEntryKind.RESOURCE,
        uri="connector://resources",
        output_schema=b'{"type":"object"}',
        name="connector-resources",
        media_type="application/json",
        body=json.dumps(body).encode(),
        annotations=PackAnnotations(),
    )


def _binding_batch(
    connector: str, mapping_key: str = "provision_binding"
) -> dict[str, Any]:
    return {
        "connector": connector,
        "kind": "records",
        "mode": "delta",
        "strict_schema": True,
        "records": [
            {
                "stream": "provisions",
                "record_id": "prov-title-1-section-1",
                "mapping_reference": f"connector:{connector}#mappings/{mapping_key}",
                "payload": {
                    "id": "prov-title-1-section-1",
                    "provision": PROVISION,
                    "declaration": DECLARATION,
                    "license": "CC0-1.0",
                },
                "updated_at": "2026-12-08T00:00:00Z",
                "provenance": {
                    "connector": connector,
                    "adapter_kind": "mcp",
                    "server": "demo-server",
                    "tool": "manifest_entries",
                    "tool_schema_sha256": "07" * 32,
                    "source_uri": "demo://provisions/title-1-section-1",
                },
            }
        ],
        "relationships": [],
        "withdrawals": [],
        "provider_checkpoint": {
            "stream": "provisions",
            "position": {"page": 1},
            "watermark": "2026-12-08T00:00:00Z",
        },
        "expected_previous_checkpoint": None,
    }


async def _submit(
    client: MedullaClient, batch: dict[str, Any], key: str
) -> SourceIngestionReceipt:
    """Submit one batch, retrying a stale scope version the writers can race."""
    for attempt in range(4):
        try:
            payload = await client._send(
                "SourceIngest",
                {"request": copy.deepcopy(batch)},
                idempotency_key=f"{key}:{uuid.uuid4().hex}",
            )
            break
        except EngineResponseError as error:
            if "STALE_VERSION" not in str(error) or attempt == 3:
                raise
            await asyncio.sleep(1 + attempt)
    outcome = TypeAdapter(SourceIngestionOutcome).validate_python(payload)
    assert outcome.outcome == "accepted", outcome
    return outcome.receipt


async def _bindings(client: MedullaClient) -> dict[str, dict[str, Any]]:
    """The committed provision bindings, keyed by provision path."""
    found: dict[str, dict[str, Any]] = {}
    for node_id, _ in await client.nodes.list_by_label("ProvisionBinding", 0):
        props = await client.nodes.properties(node_id)
        if props and props.get("provision_path"):
            found[props["provision_path"]] = props
    return found


# proves R012.3: Wiring: acceptance test -> served IndexRepository and
# SourceIngest -> served code reads.
@pytest.mark.spec("MEDULLA-REPO-INGEST-R012.3")
@pytest.mark.asyncio
async def test_declared_corpus_maps_provision_to_declaration() -> None:
    connector = f"lean-corpus-{uuid.uuid4().hex[:10]}"
    admin = await connect()
    graph = f"lean-formalization-{uuid.uuid4().hex[:8]}"
    try:
        await import_entries(admin, connector, [_declaration(connector)])
        await admin.tenants.create(graph)
    finally:
        await admin.close()
    client = await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(),
        graph_name=graph,
    )
    try:
        # ── The declared corpus ingests under the served IndexRepository ──
        # A stale scope version commits nothing, so repeating it is the
        # documented answer for this refusal class (the entailments served
        # test says so; the machine-inventory scenario retries the same race
        # on its SourceIngest writes).
        for attempt in range(4):
            try:
                indexed = await client.graph.index_repository(
                    CORPUS, scope=_scope("lean-corpus", CORPUS)
                )
                break
            except EngineResponseError as error:
                if "STALE_VERSION" not in str(error) or attempt == 3:
                    raise
                await asyncio.sleep(1 + attempt)
        assert len(indexed.file_outcomes) == len(CORPUS), "one outcome per file"
        assert all(
            outcome.verdict is not IndexFileVerdict.UNSUPPORTED
            for outcome in indexed.file_outcomes
        ), "a .lean file is never Unsupported"
        assert indexed.files_parsed == len(CORPUS)
        # The in-batch import binds; nothing else in the corpus imports.
        assert indexed.imports_resolved == 1, indexed.imports_resolved
        assert indexed.imports_unresolved == 0, indexed.imports_unresolved

        # ── The declared binding rides SourceIngest as declared data ──
        receipt = await _submit(client, _binding_batch(connector), "bindings")
        assert receipt.disposition is SourceIngestionDisposition.COMMITTED
        assert receipt.affected_count == 1

        # ── A provision walks to its formalizing declaration ──
        bindings = await _bindings(client)
        assert set(bindings) == {PROVISION}, bindings
        assert bindings[PROVISION]["formalizing_declaration"] == DECLARATION
        assert bindings[PROVISION]["license"] == "CC0-1.0"

        # The declaration is a typed code node: one kind_detail filter says
        # it is a theorem, and its proof is a digest+span reference.
        decl: dict[str, Any] | None = None
        for node_id, _ in await client.nodes.list_by_label("SYMBOL", 0):
            props = await client.nodes.properties(node_id)
            if props and props.get("name") == DECLARATION:
                decl = props
        assert decl is not None, "the formalizing declaration is not in the index"
        assert decl["kind_detail"] == "theorem"
        assert decl["language"] == "lean"
        assert decl.get("proof_digest"), "a proof-bearing theorem carries its digest"
        assert decl.get("proof_span"), "and the byte span the digest points into"

        # ── The dependency closure: the declaration's file import binds ──
        # The index binds imports between :FileVersion endpoints, not
        # file:<repo-path> ones: unit names are not repository paths, so
        # imports resolve per ref and the endpoints re-bind to the scoped
        # file-version ids (the committed graph's only file: nodes are the
        # content-keyed blobs). Resolve the two versions by label + path
        # property, then read the edge between them.
        versions: dict[str, str] = {}
        for node_id, _ in await client.nodes.list_by_label("FileVersion", 0):
            props = await client.nodes.properties(node_id)
            if props and props.get("path") in {
                "Legal/Statutes.lean",
                "Legal/Basic.lean",
            }:
                assert props["path"] not in versions, "one version per path"
                versions[props["path"]] = node_id
        assert set(versions) == {"Legal/Statutes.lean", "Legal/Basic.lean"}, versions
        assert await client.edges.has(
            versions["Legal/Statutes.lean"], versions["Legal/Basic.lean"]
        )
        edge_props = await client.edges.properties(
            versions["Legal/Statutes.lean"], versions["Legal/Basic.lean"]
        )
        assert any(edge.get("module") == "Legal.Basic" for edge in edge_props), (
            edge_props
        )

        # ── No axiom-level answer is fabricated ──
        # No symbol node carries an assumptions-shaped property: the graph
        # holds the proof's reference, never a claim about what it assumes.
        for node_id, _ in await client.nodes.list_by_label("SYMBOL", 0):
            props = await client.nodes.properties(node_id)
            for key in props or {}:
                assert "axiom" not in key and "assumption" not in key, key
        assert not any(
            key in decl for key in ("axioms", "assumptions", "justification", "sorry")
        ), "a phase-1 answer never fabricates an axiom list"

        # ── The refusal half: never half-binds ──
        # A binding whose mapping reference names a mapping the pack never
        # declared is refused whole with the stable code.
        with pytest.raises(EngineResponseError) as refused:
            await _submit(
                client, _binding_batch(connector, mapping_key="absent"), "absent"
            )
        assert "UNKNOWN_MAPPING_REFERENCE" in str(refused.value)
        # The graph still holds exactly the one declared binding — the
        # refused batch committed nothing beside it.
        assert len(await _bindings(client)) == 1
    finally:
        await client.tenants.delete(graph)
        await client.close()
