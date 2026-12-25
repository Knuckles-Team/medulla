"""Served proof for MEDULLA-DURABLE-KERNEL-R877: a knowledge bundle moves one scoped
dataset between two tenants.

Tenant A holds one graph with a document node, an embedding and a stored source
document. A exports it as a bundle, the bundle blob moves to tenant B through the blob
methods, and B imports it under a prefix. B then answers the same UQL query, the same
vector search and the same document read as A. A repeat import into the existing graph
refuses ``BUNDLE_GRAPH_EXISTS``, and a bundle with one changed byte refuses
``BUNDLE_DIGEST_MISMATCH`` and leaves no graph behind.
"""

from __future__ import annotations

import asyncio
import os
import uuid
from typing import Any

import pytest
from conftest import request_context, second_tenant_engine, tenant_request_context

from medulla.client import MedullaClient
from medulla.tenancy import tenant_graph_name

pytestmark = [pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R877")]

COMMONS = "__commons__"
CAS = "cas:sha256:"
DOCUMENT = b"the source document of the bundle"
TOKEN = "alpha-token"


async def _connect(
    context: dict[str, object], graph: str, socket_path: str | None = None
) -> MedullaClient:
    return await MedullaClient.connect(
        socket_path=socket_path or os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=context,
        graph_name=graph,
        timeout=60,
    )


async def _journey(suffix: str, tenant_b: str, socket_b: str) -> dict[str, Any]:
    graph_a = f"bundle-a-{suffix}"
    prefix = f"imp-{suffix}-"
    target = f"{prefix}{graph_a}"
    admin = await _connect(request_context(), COMMONS)
    client_a = await _connect(request_context(), graph_a)
    client_b = await _connect(tenant_request_context(tenant_b), COMMONS, socket_b)
    imported = None
    try:
        await admin.tenants.create(graph_a, "Global")
        digest = await client_a.blob.store(DOCUMENT)
        await client_a.lifecycle.batch_update(
            [
                {
                    "op": "upsert_node",
                    "id": "doc-1",
                    "properties": {
                        "type": "Doc",
                        "title": TOKEN,
                        "content_ref": f"{CAS}{digest}",
                    },
                }
            ]
        )
        await client_a._send(
            "AddEmbedding", {"node_id": "doc-1", "embedding": [1.0, 0.0, 0.0]}
        )

        receipt = await client_a._send(
            "BundleExport",
            {
                "graphs": [graph_a],
                "include_embeddings": True,
                "include_documents": True,
            },
        )
        assert receipt["bundle_ref"].startswith(CAS)
        archive = await client_a.blob.fetch(receipt["bundle_ref"].removeprefix(CAS))
        assert len(archive) == receipt["size_bytes"]

        # The blob moves to tenant B through the blob methods.
        ref_b = CAS + await client_b.blob.store(archive)
        imported = await client_b._send(
            "BundleImport",
            {
                "bundle_ref": ref_b,
                "target_graph_prefix": prefix,
                "on_conflict": "refuse",
            },
        )

        client_target = await _connect(
            tenant_request_context(tenant_b), target, socket_b
        )
        try:
            query = "MATCH (:Doc) |> RETURN title"
            rows_a = await client_a.query.uql(query)
            rows_b = await client_target.query.uql(query)
            hits_a = await client_a._send(
                "SemanticSearch", {"query_embedding": [1.0, 0.0, 0.0], "n_results": 3}
            )
            hits_b = await client_target._send(
                "SemanticSearch", {"query_embedding": [1.0, 0.0, 0.0], "n_results": 3}
            )
            props = await client_target._send("GetNodeProperties", {"node_id": "doc-1"})
            moved = await client_target.blob.fetch(
                _content_ref(props).removeprefix(CAS)
            )
        finally:
            await client_target.close()

        # A second import into the existing graph refuses, writing nothing.
        again = None
        try:
            await client_b._send(
                "BundleImport",
                {
                    "bundle_ref": ref_b,
                    "target_graph_prefix": prefix,
                    "on_conflict": "refuse",
                },
            )
        except Exception as error:
            again = str(error)

        # An import gives no graph the name that is kept for another tenant's graph.
        reserved = None
        try:
            await client_b._send(
                "BundleImport",
                {
                    "bundle_ref": ref_b,
                    "target_graph_prefix": "tenant__acme__",
                    "on_conflict": "refuse",
                },
            )
        except Exception as error:
            reserved = str(error)

        # Under the name of the own tenant the graph belongs to the tenant, and only a
        # caller who may create such a graph imports it.
        own = {
            "bundle_ref": ref_b,
            "target_graph_prefix": f"{tenant_graph_name(tenant_b)}__",
            "on_conflict": "refuse",
        }
        writer = await _connect(
            tenant_request_context(tenant_b, scopes=["kg:read", "graph:write"]),
            COMMONS,
            socket_b,
        )
        narrow = None
        try:
            await writer._send("BundleImport", own)
        except Exception as error:
            narrow = str(error)
        finally:
            await writer.close()
        without = [row["name"] for row in await client_b.tenants.list()]
        await client_b._send("BundleImport", own)

        # One changed byte of a part refuses and leaves no graph behind.
        damaged = archive.replace(TOKEN.encode(), b"alpha-tokeX", 1)
        assert damaged != archive and len(damaged) == len(archive)
        bad_ref = CAS + await client_b.blob.store(damaged)
        broken = None
        try:
            await client_b._send(
                "BundleImport",
                {
                    "bundle_ref": bad_ref,
                    "target_graph_prefix": f"bad-{suffix}-",
                    "on_conflict": "refuse",
                },
            )
        except Exception as error:
            broken = str(error)
        listed = await client_b.tenants.list()
        return {
            "imported": imported,
            "rows_a": rows_a,
            "rows_b": rows_b,
            "hits_a": hits_a,
            "hits_b": hits_b,
            "moved": moved,
            "again": again,
            "broken": broken,
            "reserved": reserved,
            "narrow": narrow,
            "without": without,
            "own": tenant_graph_name(tenant_b, graph_a),
            "types": {row["name"]: str(row["type"]) for row in listed},
            "graphs": [row["name"] for row in listed],
            "bad_graph": f"bad-{suffix}-{graph_a}",
        }
    finally:
        for client in (client_b, client_a, admin):
            await client.close()


def _content_ref(properties: Any) -> str:
    row = properties[0] if isinstance(properties, list) else properties
    if isinstance(row, (bytes, bytearray)):
        import msgpack

        row = msgpack.unpackb(row, raw=False)
    return str(row["content_ref"])


def _ids(hits: Any) -> list[str]:
    return [str(hit[0]) for hit in hits]


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R877.5")
def test_export_import_round_trip_between_tenants(clean_graph, tmp_path):
    # spec: MEDULLA-DURABLE-KERNEL-R877.5
    suffix = uuid.uuid4().hex[:8]
    tenant_b = f"tenant:bundle-b-{suffix}"
    # R877 moves a collection "between tenants or deployments". The shared
    # deployment is single-tenant — the identity-binding boundary refuses an
    # envelope claiming another tenant — so tenant B is its own deployment
    # under its own MEDULLA_TENANT: the blob moves from A's store to B's and
    # B imports, queries, searches and reads its own copy.
    with second_tenant_engine(tmp_path / "tenant-b", tenant_b) as engine_b:
        out = asyncio.run(_journey(suffix, tenant_b, engine_b.socket_path))
    imported = out["imported"]
    assert imported["triples"] == 0 and imported["provenance"] >= 1
    assert imported["embeddings"] == 1 and imported["documents"] == 1
    assert [row["skipped"] for row in imported["graphs"]] == [False]

    # Tenant B answers what tenant A answers, each at the version of its own graph.
    revisions = {"snapshot_revision", "knowledge_revision"}
    answer_a, answer_b = (
        {key: value for key, value in out[rows].items() if key not in revisions}
        for rows in ("rows_a", "rows_b")
    )
    assert answer_b == answer_a and answer_a["rows"]
    assert _ids(out["hits_b"]) == _ids(out["hits_a"]) == ["doc-1"]
    assert out["moved"] == DOCUMENT

    # A refusal names its code and writes nothing.
    assert out["again"] is not None and "BUNDLE_GRAPH_EXISTS" in out["again"]
    assert out["broken"] is not None and "BUNDLE_DIGEST_MISMATCH" in out["broken"]
    assert out["reserved"] is not None and "RESERVED_GRAPH_NAME" in out["reserved"]
    assert not [name for name in out["graphs"] if str(name).startswith("tenant__acme")]
    assert out["narrow"] is not None and "ACCESS_DENIED" in out["narrow"]
    assert out["own"] not in out["without"]
    assert out["types"][out["own"]] == "Tenant"
    assert out["bad_graph"] not in out["graphs"]
