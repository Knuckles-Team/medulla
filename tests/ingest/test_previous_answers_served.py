"""A connector built for the previous release reads the answers of this server.

MEDULLA-CONTRACT-R081.5. The requests here do not ask for the full answer, as the client
of that release does not know the field. Each answer is checked against the closed
models of that release.
"""

from __future__ import annotations

import copy
import json
import uuid
from pathlib import Path
from typing import Any

import pytest
from _previous_answers import refusals
from conftest import TEST_TENANT

import medulla.client
from medulla.client import EngineResponseError, MedullaClient

from .test_document_normalization_served import (
    VALID_TEXT,
    _documents_batch,
    _quarantine_nodes,
)
from .test_lsh_dedup_served import _document_client
from .test_source_stream_versions_served import STREAM, _close, _connector

ANSWERS = json.loads(
    (
        Path(__file__).resolve().parent.parent
        / "fixtures"
        / "previous_release"
        / "answers.json"
    ).read_text()
)["answers"]


@pytest.fixture
def previous_client(monkeypatch: pytest.MonkeyPatch) -> None:
    """The client sends the request as its caller wrote it, without the wish."""
    monkeypatch.setattr(
        medulla.client, "_asking_for_the_full_answer", lambda method, params: params
    )


async def _read(
    client: MedullaClient, answer: str, method: str, params: dict[str, Any]
) -> Any:
    """Send the request and check that the previous release reads the answer."""
    payload = await client._send(
        method,
        copy.deepcopy(params),
        idempotency_key=f"previous:{uuid.uuid4().hex}",
    )
    assert refusals(ANSWERS[answer], payload) == [], (answer, payload)
    return payload


def _pack_status(connector: str) -> dict[str, Any]:
    request = {"tenant_id": TEST_TENANT, "connector": connector}
    return {"op": {"op": "status", "request": request}}


@pytest.mark.spec("MEDULLA-CONTRACT-R081.5")
@pytest.mark.asyncio
@pytest.mark.usefixtures("previous_client")
async def test_a_connector_cycle_reads_every_answer() -> None:
    connector = _connector()
    client, graph = await _document_client(connector)
    stream = {"connector": connector, "stream": STREAM}
    try:
        status = await _read(
            client,
            "send_connector_pack_status",
            "ConnectorPack",
            _pack_status(connector),
        )
        batch = _documents_batch(connector, 2, None, [("good", VALID_TEXT)])
        receipt = await _read(
            client, "send_source_ingest", "SourceIngest", {"request": batch}
        )
        assert receipt["disposition"] == "committed"
        assert [row["connector_pack_digest"] for row in receipt["mappings"]] == [
            status["head"]["pack_digest"]
        ]
        await _read(client, "send_source_ingest_status", "SourceIngestStatus", stream)
        entry = {"namespace": "previous", "key": connector}
        await _read(
            client,
            "decode_kv_cas",
            "KvCas",
            {**entry, "expected_version": 0, "new": b"cursor"},
        )
        await _read(client, "decode_kv_get", "KvGet", entry)
    finally:
        await _close(client, graph)


@pytest.mark.spec("MEDULLA-CONTRACT-R081.5")
@pytest.mark.asyncio
@pytest.mark.usefixtures("previous_client")
async def test_a_quarantined_batch_is_refused_by_its_own_code() -> None:
    connector = _connector()
    client, graph = await _document_client(connector)
    try:
        batch = _documents_batch(connector, 2, None, [("empty", "   ")])
        with pytest.raises(EngineResponseError) as refused:
            await _read(
                client, "send_source_ingest", "SourceIngest", {"request": batch}
            )
        assert refused.value.code == "SOURCE_BATCH_QUARANTINED"
        assert "stored in quarantine" in str(refused.value)
        assert "do not send it again" in str(refused.value)
        # The batch is stored: its evidence exists.
        assert len(await _quarantine_nodes(client)) == 1
    finally:
        await _close(client, graph)


@pytest.mark.spec("MEDULLA-CONTRACT-R081.5")
@pytest.mark.asyncio
async def test_this_client_gets_the_full_answers() -> None:
    connector = _connector()
    client, graph = await _document_client(connector)
    try:
        status = await client._send("ConnectorPack", _pack_status(connector))
        assert status["head"]["content_digest"]
        batch = _documents_batch(connector, 2, None, [("good", VALID_TEXT)])
        outcome = await client._send(
            "SourceIngest",
            {"request": batch},
            idempotency_key=f"full:{uuid.uuid4().hex}",
        )
        assert outcome["outcome"] == "accepted"
    finally:
        await _close(client, graph)
