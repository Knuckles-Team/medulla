"""A description a person approved survives the next synchronisation of its record.

MEDULLA-TYPED-PACKS-R801.7: the approved text wins over the text of the source, and the text of
the source stays beside it.
"""

from __future__ import annotations

import json
import os
import uuid
from typing import Any

import msgpack
import pytest
import stewardship_support as support
from conftest import request_context
from ontology_pack_support import connect, import_entries

from medulla import ConnectorPackEntryContent
from medulla.client import SyncMedullaClient
from medulla.generated.connector_pack import PackAnnotations, PackEntryKind

STREAM = "tables"


def _declaration(connector: str) -> ConnectorPackEntryContent:
    fields = {"name": "name", "description": "description"}
    body = {
        "connector": connector,
        "schema_mappings": {"table": {"fields": fields, "ontology_class": "Dataset"}},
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


def _batch(connector: str, page: int, described: str) -> dict[str, Any]:
    def checkpoint(at: int) -> dict[str, Any]:
        return {"stream": STREAM, "position": {"page": at}}

    record = {
        "stream": STREAM,
        "record_id": "orders",
        "mapping_reference": f"connector:{connector}#mappings/table",
        "payload": {
            "name": f"orders {page}",
            "description": described,
            "_governance": {"classification": "public", "access_public": True},
        },
        "provenance": {
            "connector": connector,
            "adapter_kind": "mcp",
            "server": "demo-server",
            "tool": "list_tables",
            "tool_schema_sha256": "07" * 32,
            "source_uri": "demo://tables/orders",
        },
    }
    return {
        "connector": connector,
        "kind": "records",
        "mode": "delta",
        "strict_schema": True,
        "records": [record],
        "relationships": [],
        "withdrawals": [],
        "provider_checkpoint": checkpoint(page),
        "expected_previous_checkpoint": checkpoint(page - 1) if page > 1 else None,
    }


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R801.7")
@pytest.mark.asyncio
async def test_an_approved_description_survives_the_next_sync(
    start_medulla_server,
) -> None:
    connector = f"tables-{uuid.uuid4().hex[:10]}"
    graph = f"medulla-described-{uuid.uuid4().hex}"
    admin = await connect()
    try:
        await import_entries(admin, connector, [_declaration(connector)])
    finally:
        await admin.close()

    # The rest needs no second event loop, so it uses the client without one.
    def synced() -> None:
        client = SyncMedullaClient.connect(
            socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
            graph_name=graph,
            verified_context=request_context(),
        )

        def ingest(page: int, described: str) -> dict[str, Any]:
            client._send(
                "SourceIngest",
                {"request": _batch(connector, page, described)},
                graph,
                idempotency_key=f"tables-{page}-{uuid.uuid4().hex}",
            )
            ((node_id, _),) = client.nodes.list_by_label("Dataset")
            return {**client.nodes.properties(node_id), "id": node_id}

        def ask(method: str, op: dict[str, Any], by: Any = client) -> dict[str, Any]:
            answer = by._send(method, {"op": op}, graph)
            return answer if isinstance(answer, dict) else msgpack.unpackb(answer)

        def approve(node_id: str, text: str) -> None:
            proposal = {
                "target": node_id,
                "text": text,
                "inputs": {"lineage_refs": ["col:orders.subtotal"]},
                "state": "proposed",
            }
            author = support.assigner(graph)
            try:
                support.assign_stewards(author, graph, node_id, support.principal())
                told = ask(
                    "Glossary",
                    {"op": "propose_description", "proposal": proposal},
                    author,
                )
            finally:
                author.close()
            request = client.nodes.properties(told["iri"])["change_request"]
            review = {"op": "review", "request_id": request, "approve": True}
            ask("Stewardship", review)
            ask(
                "Glossary",
                {"op": "review_description", "proposal": told["iri"], "approve": True},
            )

        try:
            client.tenants.create(graph, graph_type="Global")
            node_id = ingest(1, "text of the source")["id"]
            approve(node_id, "approved text")
            row = client.nodes.properties(node_id)
            assert row["description"] == "approved text"
            assert row["source_description"] == "text of the source"
            row = ingest(2, "newer text of the source")
            assert (row["id"], row["name"]) == (node_id, "orders 2")
            assert row["description"] == "approved text"
            assert row["source_description"] == "newer text of the source"
            approve(node_id, "second text")
            row = ingest(3, "third text of the source")
            assert row["description"] == "second text"
            assert row["source_description"] == "third text of the source"
        finally:
            client.tenants.delete(graph)
            client.close()

    synced()
