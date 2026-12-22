"""A pack maps into a tenant's own ontology (MEDULLA-TYPED-PACKS-R819.1, R819.2).

The test imports a tenant ontology with class ``t:Server`` through ``GraphSchema``,
imports a pack whose ``target_vocabulary`` lists that ontology and whose mapping
targets ``t:Server``, ingests one row, and reads it back. A second pack that targets
``t:Server`` without listing the vocabulary refuses ``PACK_MAPPING_TARGET_UNKNOWN``; a
listed vocabulary that is not imported refuses ``PACK_VOCABULARY_NOT_IMPORTED``.
"""

from __future__ import annotations

import json
import os
import uuid
from typing import Any

import pytest
from _sparql_solutions import solution_values
from conftest import request_context
from ontology_pack_support import connect, import_entries

from medulla import ConnectorPackEntryContent
from medulla.client import MedullaClient
from medulla.generated.connector_pack import PackAnnotations, PackEntryKind

STREAM = "records"
UPDATED_AT = "2026-09-20T00:00:00Z"
RDF_TYPE = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type"


def tenant_ontology(iri: str) -> str:
    return (
        "@prefix owl: <http://www.w3.org/2002/07/owl#> .\n"
        f"<{iri}#Server> a owl:Class .\n"
        f"<{iri}#hostname> a owl:DatatypeProperty .\n"
    )


def resources(
    connector: str, target_class: str, target_field: str
) -> ConnectorPackEntryContent:
    body = {
        "connector": connector,
        "schema_mappings": {
            "record": {
                "fields": {"id": "identifier", "host": target_field},
                "ontology_class": target_class,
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


def batch(connector: str) -> dict[str, Any]:
    return {
        "connector": connector,
        "kind": "records",
        "mode": "delta",
        "strict_schema": True,
        "records": [
            {
                "stream": STREAM,
                "record_id": "srv-1",
                "mapping_reference": f"connector:{connector}#mappings/record",
                "payload": {"id": "srv-1", "host": "alpha.example"},
                "updated_at": UPDATED_AT,
                "provenance": {
                    "connector": connector,
                    "adapter_kind": "mcp",
                    "server": f"{connector}-server",
                    "tool": "list_servers",
                    "tool_schema_sha256": "07" * 32,
                    "source_uri": f"{connector}://servers/srv-1",
                },
            }
        ],
        "relationships": [],
        "withdrawals": [],
        "provider_checkpoint": {
            "stream": STREAM,
            "position": {"page": 1},
            "watermark": UPDATED_AT,
        },
        "expected_previous_checkpoint": None,
    }


def refusal_text(reply: dict[str, Any]) -> str:
    return json.dumps([reply["error"], reply.get("error_detail")])


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R819")
@pytest.mark.spec("MEDULLA-TYPED-PACKS-R819.2")
@pytest.mark.asyncio
async def test_a_pack_maps_into_a_tenant_ontology_and_unknown_vocabularies_refuse() -> (
    None
):
    admin = await connect()
    iri = f"http://example.org/tenant/{uuid.uuid4().hex}"
    server_class, hostname = f"{iri}#Server", f"{iri}#hostname"
    graph = f"tenant-vocab-{uuid.uuid4().hex[:10]}"
    # The tenant's runtime vocabularies are the ontologies imported into the
    # tenant's own graphs (MEDULLA-TYPED-PACKS-R819.1): a System import into the
    # commons names no tenant. The ontology is therefore imported into the tenant
    # graph by one principal of the tenant, and the pack below is imported by
    # another (the pack administrator).
    await admin.tenants.create(graph, graph_type="Tenant")
    try:
        imported = await admin.rdf.import_ontology(
            "tenant-ontology",
            iri,
            "1",
            tenant_ontology(iri),
            graph=graph,
            idempotency_key=f"import:{uuid.uuid4().hex}",
        )
        assert imported["changed"] is True
        client = await MedullaClient.connect(
            socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
            verified_context=request_context(),
            graph_name=graph,
        )
        try:
            # A pack that lists the vocabulary lands facts in the tenant's own class.
            listed = f"tenant-listed-{uuid.uuid4().hex[:8]}"
            result = await import_entries(
                admin,
                listed,
                [resources(listed, server_class, hostname)],
                target_vocabulary=[iri],
            )
            assert result["result"] == "imported", result
            receipt = await client._send(
                "SourceIngest",
                {"request": batch(listed)},
                idempotency_key=f"tenant-vocab:{listed}:{uuid.uuid4().hex}",
            )
            assert receipt["outcome"] == "accepted", receipt
            # `type` is the local name of the class; its IRI is `source_class_iri`.
            answer = await client.query.uql(
                f"MATCH () WHERE source_class_iri = '{server_class}'"
            )
            assert answer["kind"] == "rows" and len(answer["rows"]) == 1, answer
            props = await client.nodes.properties(answer["rows"][0]["id"])
            assert props is not None
            assert props[hostname] == "alpha.example", props
            rows = solution_values(
                await client.rdf.sparql(
                    f"SELECT ?s WHERE {{ ?s <{RDF_TYPE}> <{server_class}> }}"
                )
            )
            assert rows, "the served SPARQL query reads the row back as t:Server"

            # The same mapping without the listed vocabulary refuses, naming the term.
            unlisted = f"tenant-unlisted-{uuid.uuid4().hex[:8]}"
            reply = await import_entries(
                admin,
                unlisted,
                [resources(unlisted, server_class, hostname)],
                refusal=True,
            )
            text = refusal_text(reply)
            assert "PACK_MAPPING_TARGET_UNKNOWN" in text and server_class in text, text

            # A listed vocabulary that is not imported refuses.
            absent = f"tenant-absent-{uuid.uuid4().hex[:8]}"
            reply = await import_entries(
                admin,
                absent,
                [resources(absent, server_class, hostname)],
                target_vocabulary=[
                    f"http://example.org/never-imported/{uuid.uuid4().hex}"
                ],
                refusal=True,
            )
            assert "PACK_VOCABULARY_NOT_IMPORTED" in refusal_text(reply), reply
        finally:
            await client.close()
    finally:
        await admin.tenants.delete(graph)
        await admin.close()
