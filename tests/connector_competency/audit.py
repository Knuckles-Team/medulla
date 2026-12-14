"""Store audit of the competency journeys (MEDULLA-CQ-CONN-R067.9).

A served read of a non-materialised source stores no row of it. A journey
therefore audits what the engine stores beside the read: the registration
metadata its own ``RegisterForeignSource`` writes (the ``MetadataContract``
node, MEDULLA-UNIFIED-DATA-PLANE-R038.2.1), the engine's ontology-edit
bookkeeping its vocabulary ``ImportOntology`` attachments write (the
chain-head, edit and naming-finding nodes, MEDULLA-TYPED-PACKS-R651.3)
and — in the cross case — the ingestion artifacts the mandated
``SourceIngest`` batches add, measured phase by phase (R067.9).
"""

from __future__ import annotations

from typing import Any

from medulla.client import SyncMedullaClient

#: The labels the engine's ontology-edit bookkeeping carries (R651.3):
#: one chain-head node, one node per edit, one per naming finding.
EDIT_BOOKKEEPING_LABELS = frozenset(
    {"OntologyEditHead", "OntologyEdit", "NamingFinding"}
)


def is_engine_standing_node(node_id: str) -> bool:
    """Whether ``node_id`` is a standing node the engine itself keeps in the commons.

    The tests run in the commons graph, where the engine registers the paper
    intake schedule (``schedule:<tenant>:paper_intake``, MEDULLA-REPO-INGEST-R006.6)
    on a five-minute sweep. ``clean_graph`` clears it with everything else and
    the sweep writes it back at a moment no test chooses, so it appears between
    two reads of the store. It is the engine's own record, not a row a journey
    stored, so the audit never counts it.
    """
    return node_id.startswith("schedule:") and node_id.endswith(":paper_intake")


def stored_nodes(client: SyncMedullaClient) -> list[str]:
    """The node ids the test's own graph stores, sorted.

    Served SPARQL also reads every visible pack graph of the tenant
    (MEDULLA-MEDIA-VOCAB-R655), so a default-graph pattern sees packs other
    tests imported. A "stores no source row" check names only this graph's
    nodes, and counts nodes, not triples. The engine's own standing nodes
    (``is_engine_standing_node``) are not the test's.
    """
    return sorted(
        node_id
        for node_id in client.nodes.ids()
        if not is_engine_standing_node(node_id)
    )


def _properties_of(client: SyncMedullaClient, node_id: str) -> dict[str, Any]:
    properties = client.nodes.properties(node_id)
    assert properties is not None, node_id
    return properties


def edit_bookkeeping_nodes(client: SyncMedullaClient, node_ids: list[str]) -> list[str]:
    """The ontology-edit bookkeeping nodes among ``node_ids``, in order.

    The term check attaches every vocabulary module through served
    ``ImportOntology``, and R651.3 records each import as chain-head, edit
    and naming-finding nodes in the same commit. They are the engine's
    schema bookkeeping beside the read, not a row of any source (R067.9).
    """
    return [
        node_id
        for node_id in node_ids
        if _properties_of(client, node_id).get("label") in EDIT_BOOKKEEPING_LABELS
    ]


def registration_nodes(client: SyncMedullaClient, node_ids: list[str]) -> None:
    """Assert every named node is registration metadata or edit bookkeeping.

    ``RegisterForeignSource`` writes one ``MetadataContract`` node into the
    request graph (MEDULLA-UNIFIED-DATA-PLANE-R038.2.1): registration
    metadata, not a row of the source. Beside it the journeys allow the
    engine's ontology-edit bookkeeping their own vocabulary attachments
    write (R067.9, MEDULLA-TYPED-PACKS-R651.3), so neither family is a
    stored row of any source.
    """
    for node_id in node_ids:
        properties = _properties_of(client, node_id)
        if properties.get("label") in EDIT_BOOKKEEPING_LABELS:
            continue
        assert properties.get("type") == "MetadataContract", (node_id, properties)
