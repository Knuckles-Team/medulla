"""Served structure-aware splitting: MEDULLA-INGEST-WORKER-R920.

The engine reads a document blob into typed blocks and cuts chunks at them: never
inside a table row or a list item, with the table header and caption as context.
"""

from __future__ import annotations

import copy
import hashlib
import json
import uuid
from typing import Any

import pytest
from pydantic import TypeAdapter

from medulla.generated.source_ingestion import (
    QuarantineReason,
    SourceIngestionDisposition,
    SourceIngestionOutcome,
)

from .test_lsh_dedup_served import SOURCE_RECORD_ID
from .test_readers_served import FIXTURE_DIR, _client
from .test_source_stream_versions_served import (
    _batch,
    _close,
    _connector,
    _submit,
)

STRUCTURED_MD_SHA = "3dba35ef3521746f834d202f6cf8b7b72ee1887d92b838adc8bc7ea8677fa984"


def _record(batch: dict[str, Any], record_id: str, digest: str, media: str) -> dict:
    record = json.loads(json.dumps(batch["records"][0]))
    record["record_id"] = record_id
    record["provenance"]["source_uri"] = f"demo://structured/{record_id}"
    record["payload"] = {"id": 1, "blob": f"cas:sha256:{digest}", "media": media}
    return record


async def _atoms_of(client: Any, document_node: str) -> list[dict[str, Any]]:
    atoms: list[dict[str, Any]] = []
    for node, _ in await client.nodes.list_by_label("KnowledgeAtom", 0):
        if await client.edges.properties(node, document_node):
            atoms.append(await client.nodes.properties(node) or {})
    return atoms


# proves R920.7: Hot-path proof: a structured document splits at its blocks
@pytest.mark.spec("MEDULLA-INGEST-WORKER-R920.7")
@pytest.mark.spec("MEDULLA-INGEST-WORKER-R920.4")
@pytest.mark.asyncio
async def test_structured_document_splits_at_blocks() -> None:
    connector = _connector()
    client, graph = await _client(connector)
    try:
        body = (FIXTURE_DIR / "structured.md").read_bytes()
        assert hashlib.sha256(body).hexdigest() == STRUCTURED_MD_SHA
        digest = await client.blob.store(body)
        batch = _batch(connector, 2, None, "unused")
        batch["records"] = [_record(batch, "structured-md", digest, "text/markdown")]
        receipt = await _submit(client, batch, f"structured-{uuid.uuid4().hex[:6]}")
        assert receipt.disposition is SourceIngestionDisposition.COMMITTED
        assert receipt.documents.chunks_table == 3
        assert receipt.documents.chunks_list == 1
        assert receipt.documents.chunks_figure == 1
        assert receipt.documents.oversize_units == 0

        document_node = ""
        for node_id, _ in await client.nodes.list_by_label("Document", 0):
            props = await client.nodes.properties(node_id) or {}
            if props.get(SOURCE_RECORD_ID) == "structured-md":
                document_node = node_id
        assert document_node
        chunks: dict[int, dict[str, Any]] = {}
        for atom in await _atoms_of(client, document_node):
            chunk = atom["chunk"]
            chunks[chunk["ordinal"]] = chunk
            assert chunk["heading_path"] == ["Results"]
        tables = [c for c in chunks.values() if c["kind"] == "table"]
        assert len(tables) == 3
        for table in tables:
            roles = {span["role"] for span in table["context_spans"]}
            assert roles == {"table_header", "caption"}
    finally:
        await _close(client, graph)


# proves R920.5: Refusal: a unit larger than the hard limit quarantines
@pytest.mark.spec("MEDULLA-INGEST-WORKER-R920.5")
@pytest.mark.asyncio
async def test_giant_row_quarantines_without_projection() -> None:
    connector = _connector()
    client, graph = await _client(connector)
    try:
        giant = "| " + "x" * 20000 + " | b |\n"
        body = ("| a | b |\n| - | - |\n" + giant).encode()
        digest = await client.blob.store(body)
        batch = _batch(connector, 2, None, "unused")
        batch["records"] = [_record(batch, "giant-row", digest, "text/markdown")]
        before = len(await client.nodes.list_by_label("Document", 0))
        payload = await client._send(
            "SourceIngest",
            {"request": copy.deepcopy(batch)},
            idempotency_key=f"giant-row:{uuid.uuid4().hex}",
        )
        outcome: Any = TypeAdapter(SourceIngestionOutcome).validate_python(payload)
        assert outcome.outcome == "quarantined", outcome
        assert outcome.receipt.rule_id == "CHUNK_UNIT_TOO_LARGE"
        assert outcome.receipt.reason is QuarantineReason.NORMALIZATION_FAILED
        assert len(await client.nodes.list_by_label("Document", 0)) == before
    finally:
        await _close(client, graph)
