"""Shared served-import helpers for the ontology crosswalk and concept path tests.

Builds a pack of ``crosswalk`` / ``concept_path`` JSON entries, imports it through the
hand-written Python client and the real signed import path, and reads the committed
state back through ``OntologyInspect`` and ``GraphSchemaClasses``.
"""

from __future__ import annotations

import asyncio
import hashlib
import json
import os
import struct
import time
import uuid
from pathlib import Path
from typing import Any

import msgpack
from conftest import request_context
from test_connector_pack_client import _catalog
from test_connector_pack_planted import (
    IMPORTER,
    _bind,
    _body_tenant,
    _context,
    pack_admin_client,
)

from medulla import (
    ConnectorPackArchiveBuilder,
    ConnectorPackClient,
    ConnectorPackEntryContent,
)
from medulla.client import (
    EngineResponseError,
    MedullaClient,
    _decode_send_result,
)
from medulla.connector_pack import connector_pack_import_key
from medulla.generated import reasoning
from medulla.generated.connector_pack import (
    PackAnnotations,
    PackEntryKind,
    PackHeadRef,
    PackProducer,
)

FIXTURE = (
    Path(__file__).resolve().parents[1]
    / "fixtures"
    / "ontology_crosswalk"
    / "core_metadata.json"
)
FIXTURE_SHA256 = "58b059a142a0f55278171e8b51c8d89fad4dbf656a97afa8d13b0d2d65be8bfc"
DOMAIN_FIXTURE_SHA256 = {
    "medical": "99691ce58be28a282e4d609532b4adc6380043569e1a46f6e2315e71662a27d8",
    "technology": "a2100976830c6e90b2f9f9be6fc3f4d545595965a2d19dfb6bf3b4c4b89b2f76",
    "labor": "ef43ebc5f67555b83d31f8afdb29e0d7e3ee98b81dc8f9beb248f3c42280d2d8",
}
# Under the per-test timeout (900 s); a rejected projection still fails at once.
PROJECTION_WAIT_SECONDS = 600


def load_fixture() -> dict[str, Any]:
    raw = FIXTURE.read_bytes()
    assert hashlib.sha256(raw).hexdigest() == FIXTURE_SHA256
    return json.loads(raw)


def load_domain_fixture(name: str) -> dict[str, Any]:
    """One domain crosswalk fixture (``medical``, ``technology``, ``labor``),
    hash-checked."""
    raw = (FIXTURE.parent / f"{name}.json").read_bytes()
    assert hashlib.sha256(raw).hexdigest() == DOMAIN_FIXTURE_SHA256[name]
    return json.loads(raw)


def crosswalk_digest(record: dict[str, Any]) -> str:
    """The record digest the engine recomputes (``compute_content_digest``)."""

    def field(value: str) -> bytes:
        data = value.encode()
        return struct.pack(">Q", len(data)) + data

    out = b"medulla.vocabulary_crosswalk" + struct.pack(">H", record["schema_version"])
    for name in ("source_class_iri", "target_class_iri", "relation"):
        out += field(record[name])
    for name in ("source_revision", "target_vocabulary_revision", "origin"):
        out += field(record[name])
    targets = record["approved_target_declarations"]
    out += struct.pack(">Q", len(targets))
    for target in targets:
        out += field(target["class_iri"]) + field(target["category"])
    return hashlib.sha256(out).hexdigest()


def crosswalk_record(
    mapping: dict[str, Any], fixture: dict[str, Any], revision: str, **override: Any
) -> dict[str, Any]:
    record: dict[str, Any] = {
        "schema_version": fixture["schema_version"],
        "source_class_iri": mapping["source_class_iri"],
        "target_class_iri": mapping["target_class_iri"],
        "relation": mapping["relation"],
        "source_revision": revision,
        "target_vocabulary_revision": fixture["target_vocabulary_revision"],
        "origin": fixture["origin"],
        "content_digest": "",
        "approved_target_declarations": [
            {
                "class_iri": mapping["target_class_iri"],
                "category": mapping["target_category"],
            }
        ],
    }
    record.update(override)
    record["content_digest"] = crosswalk_digest(record)
    return record


def json_entry(
    kind: PackEntryKind, scheme: str, connector: str, name: str, body: Any
) -> ConnectorPackEntryContent:
    return ConnectorPackEntryContent(
        kind=kind,
        uri=f"{scheme}://{connector}/{name}",
        name=name,
        media_type="application/json",
        body=json.dumps(body, sort_keys=True).encode(),
        annotations=PackAnnotations(),
    )


def crosswalk_entry(
    connector: str, name: str, record: dict[str, Any]
) -> ConnectorPackEntryContent:
    return json_entry(PackEntryKind("crosswalk"), "crosswalk", connector, name, record)


def concept_path_entry(
    connector: str, name: str, record: dict[str, Any]
) -> ConnectorPackEntryContent:
    return json_entry(
        PackEntryKind("concept_path"), "concept-path", connector, name, record
    )


def ontology_entry(connector: str, name: str, turtle: str) -> ConnectorPackEntryContent:
    return ConnectorPackEntryContent(
        kind=PackEntryKind.ONTOLOGY,
        uri=f"ontology://{connector}/{name}.ttl",
        name=name,
        media_type="text/turtle",
        body=turtle.encode(),
        annotations=PackAnnotations(),
    )


async def connect() -> MedullaClient:
    return await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(),
    )


async def core_revision(client: MedullaClient) -> str:
    """The pinned vocabulary revision: the composed digest of the core catalog.

    The shared graph's composed digest moves as soon as any test attaches a pack or an
    approved source to it, so the core digest is read from a fresh graph whose schema is
    the core catalog alone.
    """
    graph = f"core-revision-{uuid.uuid4().hex[:8]}"
    await client.tenants.create(graph)
    fresh = await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(),
        graph_name=graph,
    )
    try:
        view = await reasoning.send_ontology_inspect(
            fresh, {"documents": [], "source_ids": []}
        )
        await fresh.tenants.delete(graph)
    finally:
        await fresh.close()
    assert view.composed_digest
    return view.composed_digest


async def import_entries(
    client: MedullaClient,
    connector: str,
    entries: list[ConnectorPackEntryContent],
    expected_head: PackHeadRef | None = None,
    target_vocabulary: list[str] | None = None,
    refusal: bool = False,
) -> dict[str, Any]:
    """Import one pack and return the decoded ``ConnectorPack.Import`` result.

    ``expected_head`` is the head a reimport replaces; ``None`` is a first import.
    ``target_vocabulary`` lists the tenant vocabularies the pack's mappings target
    (MEDULLA-TYPED-PACKS-R819.1). With ``refusal`` the engine's error reply is returned
    instead of a decoded result.
    """
    # MEDULLA-TYPED-PACKS-R074.1/R074.2: bind, upload and import run as the
    # provisioned pack-admin importer the binding names; the caller's client is
    # used only for its engine and graph binding, which the importer client
    # mirrors (a test may run its own spawned engine).
    # A spawned engine authenticates with its own secret; the importer speaks with the
    # caller's, the way the caller's own client does.
    secret = getattr(client, "_auth_secret", "") or None
    caller_context = client._verified_context
    importer = await pack_admin_client(
        socket_path=client._socket_path,
        tenant=caller_context.get("tenant") if caller_context else None,
        graph_name=client._graph_name,
        **({"auth_secret": secret} if secret else {}),
    )
    try:
        await _bind(importer, connector, IMPORTER)
        server = ConnectorPackEntryContent(
            kind=PackEntryKind.MCP_SERVER,
            uri=f"mcp-server://{connector}",
            name=connector,
            media_type="application/json",
            body=json.dumps({"name": connector}).encode(),
            annotations=PackAnnotations(contract_version="1.0.0"),
        )
        packs = ConnectorPackClient(importer)
        archive = ConnectorPackArchiveBuilder.build(server, entries)
        blob = await packs.upload_archive(
            archive, operation_key=f"ontology-pack:{connector}:{uuid.uuid4().hex}"
        )
        index = archive.index(
            connector=connector,
            blob_digest=blob,
            server_package_version="1.0.0",
            producer=PackProducer(name="ontology-pack-test", version="1"),
            catalog=_catalog(),
            target_vocabulary=target_vocabulary,
        )
        key = connector_pack_import_key(connector, index.pack_digest, expected_head)
        request = importer._build_send_request(
            "ConnectorPack",
            {
                "op": {
                    "op": "import",
                    "request": {
                        "context": _context(key, _body_tenant(importer)),
                        "index": index.model_dump(mode="json"),
                        "expected_head": (
                            None
                            if expected_head is None
                            else expected_head.model_dump(mode="json")
                        ),
                        "allow_mass_withdrawal": False,
                    },
                }
            },
            req_id=importer._next_id(),
            target_graph=importer._graph_name,
            idempotency_key=key,
        )
        reply = await importer._roundtrip(
            msgpack.packb(request, use_bin_type=True),
            req_id=request["id"],
            method="ConnectorPack",
        )
    finally:
        await importer.close()
    if refusal:
        assert reply.get("error"), reply
        return reply
    assert not reply.get("error"), reply
    return _decode_send_result("ConnectorPack", reply.get("result"))


def violation_codes(result: dict[str, Any]) -> set[str]:
    assert result["result"] == "rejected", result
    return {violation["code"] for violation in result["violations"]}


async def attach_pack(client: MedullaClient, connector: str) -> str:
    """Attach the connector's visible pack head; returns the composed digest."""
    # R009 gates visibility on projection and sets no latency bound. One worker projects
    # heads in order and each projection re-reasons the core corpus (15-30 s per pack on
    # a loaded build host), so under the full suite a head can queue behind several
    # others; 240 s failed 3 of 5 gate runs. The budget covers that queue. Making each
    # projection cheaper is planned engine work.
    deadline = time.monotonic() + PROJECTION_WAIT_SECONDS
    while True:
        try:
            committed = await reasoning.send_graph_schema(
                client,
                {
                    "op": {
                        "op": "attach_pack",
                        "connector": connector,
                        "if_composed_digest": None,
                    }
                },
                idempotency_key=f"attach-pack:{connector}:{uuid.uuid4().hex}",
            )
            return committed.composed_digest
        except EngineResponseError as error:
            if (
                "ATTACH_PACK_HEAD_NOT_VISIBLE" not in str(error)
                or time.monotonic() > deadline
            ):
                raise
            await asyncio.sleep(0.5)


async def inspect_committed(client: MedullaClient) -> Any:
    return await reasoning.send_ontology_inspect(
        client, {"documents": [], "source_ids": []}
    )
