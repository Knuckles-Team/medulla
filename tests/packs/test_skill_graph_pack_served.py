"""MEDULLA-TYPED-PACKS-R700.3 to R700.6 served acceptance: skill graph bundles.

A pack ``Skill`` entry that declares ``skill_type: graph`` names a graph whose
``skill_file`` entries (``SKILL.md``, ``index.json``, ``sources.json`` and the
``reference/`` files) are validated inside the served ``ConnectorPack.Import``
before anything commits. A conformant bundle imports atomically and its skill
renders on demand in the served fleet catalog listing. A bundle with a wrong
digest, no ``index.json`` or a manifest path with no entry is refused with the
code that names the failing path, and the refused import leaves the durable pack
head and its conformance evidence unchanged.
"""

from __future__ import annotations

import hashlib
import json
import sys
import uuid
from pathlib import Path

import pytest
from conftest import TEST_TENANT

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "typed_packs"))
from ontology_pack_support import (
    attach_pack,
    connect,
    import_entries,
    ontology_entry,
    violation_codes,
)
from test_connector_pack_planted import (
    IMPORTER as PLANTED_IMPORTER,
)
from test_connector_pack_planted import (
    _bind,
    _check,
    _import,
    _pack_op,
    pack_admin_client,
)

from medulla import ConnectorPackEntryContent
from medulla.client import EngineResponseError, MedullaClient
from medulla.fleet_catalog import FleetCatalogClient
from medulla.generated import reasoning
from medulla.generated.connector_pack import (
    ConformanceEvidence,
    PackAnnotations,
    PackEntryKind,
    PackHeadRef,
    PackRef,
)
from medulla.generated.fleet_catalog import (
    DiscoveryCounts,
    DiscoveryOutcomeReachable,
    DiscoveryScopeTenantLocal,
    FleetDiscoveryRecordRequest,
)
from medulla.testing.synthetic.packs import content as synthetic_content
from medulla.testing.synthetic.packs.malformed import (
    added,
    base_spec,
    case,
    first,
)

ABSENT = "CONFORMANCE_EVIDENCE_ABSENT"


def _sha(text: str) -> str:
    return hashlib.sha256(text.encode()).hexdigest()


def _file(graph: str, path: str, text: str) -> ConnectorPackEntryContent:
    return ConnectorPackEntryContent(
        kind=PackEntryKind.SKILL_FILE,
        uri=f"skill-file://{graph}/{path}",
        name=f"{graph}/{path}",
        media_type="application/json" if path.endswith(".json") else "text/markdown",
        body=text.encode(),
        annotations=PackAnnotations(),
        references=(
            PackRef(kind=PackEntryKind.SKILL, uri=f"skill://{graph}/SKILL.md"),
        ),
    )


def _graph_entries(
    graph: str,
    *,
    bad_hash: bool = False,
    with_index: bool = True,
    ghost_path: bool = False,
) -> list[ConnectorPackEntryContent]:
    skill_md = (
        f"---\nname: {graph}\ndescription: A graph skill.\n"
        f"skill_type: graph\n---\n# {graph}\n"
    )
    reference = "reference one\n"
    index = json.dumps({"sections": [{"path": "reference/one.md"}]})
    declared = {
        "SKILL.md": _sha(skill_md),
        "reference/one.md": _sha("other text" if bad_hash else reference),
        "index.json": _sha(index),
    }
    if ghost_path:
        declared["reference/ghost.md"] = _sha("ghost")
    sources = json.dumps(
        {"files": [{"path": p, "sha256": f"sha256:{d}"} for p, d in declared.items()]}
    )
    skill = ConnectorPackEntryContent(
        kind=PackEntryKind.SKILL,
        uri=f"skill://{graph}/SKILL.md",
        name=graph,
        media_type="text/markdown",
        body=skill_md.encode(),
        annotations=PackAnnotations(),
    )
    entries = [
        skill,
        _file(graph, "SKILL.md", skill_md),
        _file(graph, "reference/one.md", reference),
        _file(graph, "sources.json", sources),
    ]
    if with_index:
        entries.append(_file(graph, "index.json", index))
    return entries


async def _evidence(client: MedullaClient, connector: str) -> ConformanceEvidence:
    raw = await _pack_op(
        client,
        "conformance_evidence",
        {"tenant_id": TEST_TENANT, "connector": connector},
        f"graph-evidence:{connector}:{uuid.uuid4().hex}",
    )
    return ConformanceEvidence.model_validate(raw)


def _details(result: dict) -> list[str]:
    assert result["result"] == "rejected", result
    return [violation["detail"] for violation in result["violations"]]


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R700.3")
@pytest.mark.asyncio
async def test_bundle_validated_in_import_and_candidate_renders_on_demand() -> None:
    client = await connect()
    try:
        connector = f"graph-{uuid.uuid4().hex[:8]}"
        graph = "billing"

        # A bundle whose digest is wrong is validated in the import and refused.
        bad = await import_entries(
            client, connector, _graph_entries(graph, bad_hash=True)
        )
        assert any(
            d.startswith("SKILL_GRAPH_HASH_MISMATCH: reference/one.md")
            for d in _details(bad)
        ), bad

        # A conformant bundle commits through the one atomic import.
        imported = await import_entries(client, connector, _graph_entries(graph))
        assert imported["result"] == "imported", imported
        evidence = await _evidence(client, connector)
        assert evidence.pack_digest == imported["receipt"]["pack_digest"]

        # The skill renders on demand in the served catalog listing.
        catalog = FleetCatalogClient(client)
        await catalog.record_discovery(
            FleetDiscoveryRecordRequest(
                server_name=f"{connector}-server",
                scope=DiscoveryScopeTenantLocal(authority="tenant_local"),
                connector=connector,
                outcome=DiscoveryOutcomeReachable(probe="reachable"),
                counts=DiscoveryCounts(prompts=0, resources=0, skills=1, tools=0),
            )
        )
        rows = await catalog.list_all("skills")
        mine = [
            row.row
            for row in rows
            if row.row.component.connector == connector
            and row.row.component.name == graph
        ]
        assert len(mine) == 1, rows
        assert mine[0].package is not None, mine[0].package_refusal
        assert len(mine[0].package.digest) == 64
    finally:
        await client.close()


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R700.4")
@pytest.mark.asyncio
async def test_hash_index_and_entry_refusals_leave_state_unchanged() -> None:
    client = await connect()
    try:
        connector = f"graph-refuse-{uuid.uuid4().hex[:8]}"
        graph = "payments"
        cases = {
            "SKILL_GRAPH_HASH_MISMATCH: reference/one.md": {"bad_hash": True},
            "SKILL_GRAPH_INDEX_MISSING: index.json": {"with_index": False},
            "SKILL_GRAPH_ENTRY_MISSING: reference/ghost.md": {"ghost_path": True},
        }

        # A refused first import commits nothing: no evidence exists afterwards.
        for expected, options in cases.items():
            result = await import_entries(
                client, connector, _graph_entries(graph, **options)
            )
            details = _details(result)
            assert any(d.startswith(expected) for d in details), (expected, details)
            with pytest.raises(EngineResponseError, match=ABSENT):
                await _evidence(client, connector)

        # A refused reimport leaves the committed head and evidence as they were.
        first = await import_entries(client, connector, _graph_entries(graph))
        assert first["result"] == "imported", first
        before = await _evidence(client, connector)
        head = first["receipt"]
        expected_head = PackHeadRef(
            binding_revision=head["binding_revision"], pack_digest=head["pack_digest"]
        )
        for expected, options in cases.items():
            result = await import_entries(
                client,
                connector,
                _graph_entries(graph, **options),
                expected_head=expected_head,
            )
            assert result["result"] == "rejected", (expected, result)
        after = await _evidence(client, connector)
        assert after == before
        assert after.pack_digest == head["pack_digest"]
    finally:
        await client.close()


RULES = {
    "skill_graph.entries_present",
    "skill_graph.hashes_match",
    "skill_graph.front_matter",
    "skill_graph.index_sections",
}


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R700.5")
@pytest.mark.asyncio
async def test_receipt_lists_every_checked_rule() -> None:
    client = await connect()
    try:
        connector = f"graph-receipt-{uuid.uuid4().hex[:8]}"
        imported = await import_entries(client, connector, _graph_entries("ledger"))
        assert imported["result"] == "imported", imported
        # The receipt carries every rule the import checked and no violation.
        conformance = imported["receipt"]["conformance"]
        assert set(conformance["checked_rules"]) == RULES
        assert conformance["violations"] == []

        # A pack with no graph skill carries no conformance report.
        plain = await import_entries(
            client, f"plain-{uuid.uuid4().hex[:8]}", [_plain_skill("note")]
        )
        assert plain["result"] == "imported", plain
        assert plain["receipt"].get("conformance") is None
    finally:
        await client.close()


def _plain_skill(name: str) -> ConnectorPackEntryContent:
    return ConnectorPackEntryContent(
        kind=PackEntryKind.SKILL,
        uri=f"skill://{name}/SKILL.md",
        name=name,
        media_type="text/markdown",
        body=(
            f"---\nname: {name}\ndescription: A plain skill.\n---\n# {name}\n"
        ).encode(),
        annotations=PackAnnotations(),
    )


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R700.6")
@pytest.mark.asyncio
async def test_bad_hash_refused_and_conformant_pack_imports() -> None:
    client = await connect()
    try:
        connector = f"graph-journey-{uuid.uuid4().hex[:8]}"
        graph = "inventory"
        bad = await import_entries(
            client, connector, _graph_entries(graph, bad_hash=True)
        )
        assert any(
            d.startswith("SKILL_GRAPH_HASH_MISMATCH: reference/one.md")
            for d in _details(bad)
        ), bad
        with pytest.raises(EngineResponseError, match=ABSENT):
            await _evidence(client, connector)

        good = await import_entries(client, connector, _graph_entries(graph))
        assert good["result"] == "imported", good
        evidence = await _evidence(client, connector)
        assert evidence.pack_digest == good["receipt"]["pack_digest"]
    finally:
        await client.close()


# proves R700.8: Graph reference files import as skill files
@pytest.mark.spec("MEDULLA-TYPED-PACKS-R700.8")
@pytest.mark.asyncio
async def test_graph_files_import_and_limit_refuses() -> None:
    client = await connect()
    try:
        # A graph with index.json, sources.json and reference files imports.
        graph = await import_entries(
            client, f"graph-files-{uuid.uuid4().hex[:8]}", _graph_entries("catalog")
        )
        assert graph["result"] == "imported", graph

        # A skill that is not a graph still carries a supporting file (D11).
        plain = await import_entries(
            client,
            f"plain-files-{uuid.uuid4().hex[:8]}",
            [_plain_skill("deploy"), _file("deploy", "scripts/run.sh", "echo ok\n")],
        )
        assert plain["result"] == "imported", plain

        # A graph's files count toward the pack bounds. R023.1 WITHDREW the
        # entry cap, so the real bound is bytes: 4,800 skill_file entries whose
        # paths carry the planted g2_index's 2,200-char padding push the encoded
        # index past MAX_PACK_INDEX_BYTES (16 MiB), and preflight refuses the
        # import with PACK_TOO_LARGE at the early index-bound check -- before
        # any commit, so the durable head and its evidence stay unchanged.
        connector = f"graph-over-{uuid.uuid4().hex[:8]}"
        spec = base_spec(0, connector)
        skill = first(spec, "skill")
        pad = "p" * 2_200
        files = [
            synthetic_content.skill_file(skill, f"reference/{i:05d}.md{pad}", b"x")
            for i in range(4_800)
        ]
        oversized = case(
            "G2",
            "graph_files_over_index_bound",
            "4,800 padded skill_file entries over the 16 MiB index bound",
            added(spec, *files),
            ("PACK_TOO_LARGE",),
        )
        # MEDULLA-TYPED-PACKS-R074.1/R074.2: bind and import run as the
        # provisioned pack-admin importer the binding names.
        packs = await pack_admin_client()
        try:
            await _bind(packs, connector, PLANTED_IMPORTER)
            try:
                outcome = await _import(packs, oversized.pack, expected_head=None)
            except (RuntimeError, ValueError) as error:
                outcome = error
        finally:
            await packs.close()
        _check(oversized, outcome)
        with pytest.raises(EngineResponseError, match=ABSENT):
            await _evidence(client, connector)
    finally:
        await client.close()


CORE = "https://knuckles-team.github.io/ontology/core#"
LAYER_NS = "https://knuckles-team.github.io/ontology/skillgraph/"


def _layer_turtle(iri: str) -> str:
    return (
        "@prefix owl: <http://www.w3.org/2002/07/owl#> .\n"
        "@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .\n"
        f"<{iri}> a owl:Ontology .\n"
        f"<{iri}#Concept> a owl:Class ; rdfs:subClassOf <{CORE}CreativeWork> .\n"
    )


# proves R701.3: Wiring
@pytest.mark.spec("MEDULLA-TYPED-PACKS-R701.3")
@pytest.mark.asyncio
async def test_layer_classes_read_through_core_class() -> None:
    client = await connect()
    try:
        connector = f"graph-layer-{uuid.uuid4().hex[:8]}"
        graph = "taxonomy"
        iri = f"{LAYER_NS}{graph}"
        entries = _graph_entries(graph) + [
            ontology_entry(connector, f"skillgraph/{graph}", _layer_turtle(iri))
        ]
        imported = await import_entries(client, connector, entries)
        assert imported["result"] == "imported", imported
        await attach_pack(client, connector)

        # The layer's class is read through the core class it rolls up to.
        # The composed schema pages at most 1000 terms per call (R077: a
        # limit outside 1..=1000 refuses SCHEMA_TERM_PAGE_INVALID), so the
        # walk follows next_cursor until the term is found.
        found = False
        cursor = None
        while not found:
            page = await reasoning.send_graph_schema_classes(
                client, {"kind": "class", "cursor": cursor, "limit": 1000}
            )
            found = f"{iri}#Concept" in {term.iri for term in page.terms}
            cursor = page.next_cursor
            if cursor is None:
                break
        assert found, f"{iri}#Concept not found in the composed class walk"
    finally:
        await client.close()


# proves R701.4: Refusal
@pytest.mark.spec("MEDULLA-TYPED-PACKS-R701.4")
@pytest.mark.asyncio
async def test_layer_refusals_leave_state_unchanged() -> None:
    client = await connect()
    try:
        connector = f"graph-layer-refuse-{uuid.uuid4().hex[:8]}"
        graph = "catalog"

        # A layer that declares another ontology IRI than its layer IRI.
        foreign = await import_entries(
            client,
            connector,
            _graph_entries(graph)
            + [
                ontology_entry(
                    connector,
                    f"skillgraph/{graph}",
                    _layer_turtle("https://example.org/ontology/other"),
                )
            ],
        )
        assert "SKILL_GRAPH_LAYER_IRI_MISMATCH" in violation_codes(foreign), foreign
        assert any(
            "https://example.org/ontology/other" in v["detail"]
            for v in foreign["violations"]
        )

        # A layer entry whose graph skill is not in the pack.
        orphaned = await import_entries(
            client,
            connector,
            [
                ontology_entry(
                    connector,
                    f"skillgraph/{graph}",
                    _layer_turtle(f"{LAYER_NS}{graph}"),
                )
            ],
        )
        assert "SKILL_GRAPH_LAYER_WITHOUT_GRAPH" in violation_codes(orphaned), orphaned

        # Neither refusal committed anything.
        with pytest.raises(EngineResponseError, match=ABSENT):
            await _evidence(client, connector)
    finally:
        await client.close()


# proves R701.5: Hot-path proof
@pytest.mark.spec("MEDULLA-TYPED-PACKS-R701.5")
@pytest.mark.asyncio
async def test_layered_graph_imports_and_orphan_layer_refuses() -> None:
    """Verifies MEDULLA-TYPED-PACKS-R701.5: one layered pack commits, two refuse."""
    client = await connect()
    try:
        graph = "taxonomy"
        iri = f"{LAYER_NS}{graph}"

        # A pack built from a layered graph commits.
        good = f"graph-layer-ok-{uuid.uuid4().hex[:8]}"
        imported = await import_entries(
            client,
            good,
            _graph_entries(graph)
            + [ontology_entry(good, f"skillgraph/{graph}", _layer_turtle(iri))],
        )
        assert imported["result"] == "imported", imported

        # A layer whose class does not roll up to a core class is refused.
        orphan = f"graph-layer-orphan-{uuid.uuid4().hex[:8]}"
        orphan_turtle = (
            "@prefix owl: <http://www.w3.org/2002/07/owl#> .\n"
            f"<{iri}> a owl:Ontology .\n"
            f"<{iri}#Stray> a owl:Class .\n"
        )
        refused = await import_entries(
            client,
            orphan,
            _graph_entries(graph)
            + [ontology_entry(orphan, f"skillgraph/{graph}", orphan_turtle)],
        )
        assert "ONTOLOGY_ORPHAN" in violation_codes(refused), refused

        # A layer that imports the core ontology is refused.
        importing = f"graph-layer-core-{uuid.uuid4().hex[:8]}"
        core_turtle = (
            "@prefix owl: <http://www.w3.org/2002/07/owl#> .\n"
            f"<{iri}> a owl:Ontology ; owl:imports <{CORE.rstrip('#')}> .\n"
        )
        refused_core = await import_entries(
            client,
            importing,
            _graph_entries(graph)
            + [ontology_entry(importing, f"skillgraph/{graph}", core_turtle)],
        )
        assert "ONTOLOGY_PACK_IMPORTS_CORE" in violation_codes(refused_core), (
            refused_core
        )

        for connector in (orphan, importing):
            with pytest.raises(EngineResponseError, match=ABSENT):
                await _evidence(client, connector)
    finally:
        await client.close()
