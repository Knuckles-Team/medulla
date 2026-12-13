"""Store audit of the competency journeys (MEDULLA-CQ-CONN-R067.9).

A served read of a non-materialised source stores no row of it. A journey
therefore audits what the engine stores beside the read: the registration
metadata its own ``RegisterForeignSource`` writes (the ``MetadataContract``
node, MEDULLA-UNIFIED-DATA-PLANE-R038.2.1) and — in the cross case — the
ingestion artifacts the mandated ``SourceIngest`` batches add, measured
phase by phase (R067.9).
"""

from __future__ import annotations

from medulla.client import SyncMedullaClient


def stored_nodes(client: SyncMedullaClient) -> list[str]:
    """The node ids the test's own graph stores, sorted.

    Served SPARQL also reads every visible pack graph of the tenant
    (MEDULLA-MEDIA-VOCAB-R655), so a default-graph pattern sees packs other
    tests imported. A "stores no source row" check names only this graph's
    nodes, and counts nodes, not triples.
    """
    return sorted(client.nodes.ids())


def registration_nodes(client: SyncMedullaClient, node_ids: list[str]) -> None:
    """Assert every named node is the registration metadata contract.

    ``RegisterForeignSource`` writes one ``MetadataContract`` node into the
    request graph (MEDULLA-UNIFIED-DATA-PLANE-R038.2.1): registration
    metadata, not a row of the source, so the journeys allow exactly these
    nodes beside the read (MEDULLA-CQ-CONN-R067.9).
    """
    for node_id in node_ids:
        properties = client.nodes.properties(node_id)
        assert properties is not None, node_id
        assert properties.get("type") == "MetadataContract", (node_id, properties)
