"""Served derived text: MEDULLA-INGEST-WORKER-R922.

A scanned page and a figure are listed as visual units; the recorded OCR and vision
batches make them derived atoms that name the model that produced them.
"""

from __future__ import annotations

import copy
import hashlib
import json
import uuid
from typing import Any

import pytest

from medulla.generated.source_ingestion import SourceIngestionDisposition

from .test_readers_served import FIXTURE_DIR, _client
from .test_source_stream_versions_served import (
    STREAM,
    _batch,
    _close,
    _connector,
    _submit,
)

DERIVED_DIR = FIXTURE_DIR.parent / "derived"
PDF = "application/pdf"
DOCX = "application/vnd.openxmlformats-officedocument.wordprocessingml.document"


async def _ingest_visual(
    client: Any, connector: str, page: int = 2, previous: int | None = None
) -> Any:
    batch = _batch(connector, page, previous, "unused")
    template = batch["records"][0]
    records = []
    for index, (name, media) in enumerate(
        (("scanned.pdf", PDF), ("figure.docx", DOCX))
    ):
        digest = await client.blob.store((FIXTURE_DIR / name).read_bytes())
        record = json.loads(json.dumps(template))
        record["record_id"] = f"visual-{name}"
        record["provenance"]["source_uri"] = f"demo://visual/{name}"
        record["payload"] = {
            "id": index + 1,
            "blob": f"cas:sha256:{digest}",
            "media": media,
        }
        records.append(record)
    batch["records"] = records
    return await _submit(client, batch, f"visual-{uuid.uuid4().hex[:6]}")


def _derived_batch(connector: str, fixture: str, document_id: str, page: int) -> dict:
    derived = json.loads((DERIVED_DIR / fixture).read_text())
    derived["document_id"] = document_id
    return {
        "connector": connector,
        "kind": "derived_fragments",
        "mode": "delta",
        "strict_schema": True,
        "records": [],
        "relationships": [],
        "withdrawals": [],
        "extension": {"derived_fragments": derived},
        "provider_checkpoint": {"stream": STREAM, "position": {"derived": page}},
        "expected_previous_checkpoint": None,
    }


async def _send(client: Any, batch: dict[str, Any]) -> Any:
    return await client._send(
        "SourceIngest",
        {"request": copy.deepcopy(batch)},
        idempotency_key=f"derived:{uuid.uuid4().hex}",
    )


def _unit_ids(receipt: Any) -> dict[str, tuple[str, str, Any]]:
    """`file sha256 -> (document id, file sha256, units)` from the receipt."""
    return {
        listed.file_sha256: (listed.document_id, listed.file_sha256, listed.units)
        for listed in receipt.visual
    }


# proves R922.4: Refusal: derived batches that do not match a listed unit
@pytest.mark.spec("MEDULLA-INGEST-WORKER-R922.4")
@pytest.mark.asyncio
async def test_each_derived_refusal_writes_nothing() -> None:
    connector = _connector()
    client, graph = await _client(connector)
    try:
        receipt = await _ingest_visual(client, connector)
        scanned_sha = hashlib.sha256(
            (FIXTURE_DIR / "scanned.pdf").read_bytes()
        ).hexdigest()
        document_id, _, _ = _unit_ids(receipt)[scanned_sha]
        atoms_before = len(await client.nodes.list_by_label("KnowledgeAtom", 0))
        good = _derived_batch(connector, "derived_scanned.json", document_id, 1)

        def refused(mutate: Any) -> dict[str, Any]:
            batch = copy.deepcopy(good)
            mutate(batch["extension"]["derived_fragments"])
            return batch

        cases = {
            "DERIVED_DOCUMENT_UNKNOWN": [
                refused(lambda d: d.update(document_id="absent-node")),
                refused(lambda d: d.update(file_sha256="cd" * 32)),
            ],
            "DERIVED_UNIT_UNKNOWN": [
                refused(lambda d: d["items"][0].update(unit_id="0123456789abcdef:9:9"))
            ],
            "DERIVED_PROVENANCE_MISSING": [
                refused(lambda d: d["items"][0]["model"].update(model_id=" "))
            ],
            "INVALID_ARGUMENT": [
                refused(lambda d: d["items"][0].update(confidence=2.0)),
                refused(lambda d: d.update(items=[])),
            ],
        }
        for code, batches in cases.items():
            for batch in batches:
                with pytest.raises(Exception, match=code):
                    await _send(client, batch)
        assert len(await client.nodes.list_by_label("KnowledgeAtom", 0)) == atoms_before
    finally:
        await _close(client, graph)


# proves R922.6: Hot-path proof: a scanned page and a figure become derived atoms
@pytest.mark.spec("MEDULLA-INGEST-WORKER-R922.6")
@pytest.mark.spec("MEDULLA-INGEST-WORKER-R922.3")
@pytest.mark.spec("MEDULLA-INGEST-WORKER-R922.5")
@pytest.mark.asyncio
async def test_scanned_page_and_figure_become_derived_atoms() -> None:
    connector = _connector()
    client, graph = await _client(connector)
    try:
        receipt = await _ingest_visual(client, connector)
        assert receipt.disposition is SourceIngestionDisposition.COMMITTED
        kinds = sorted(
            unit.kind for _, _, units in _unit_ids(receipt).values() for unit in units
        )
        assert kinds == ["figure", "image_only_page"]

        scanned_sha = hashlib.sha256(
            (FIXTURE_DIR / "scanned.pdf").read_bytes()
        ).hexdigest()
        document_id, _, _ = _unit_ids(receipt)[scanned_sha]
        state = (await client.nodes.properties(document_id) or {})["text_state"]
        assert state == "awaiting_derivation"

        figure_sha = hashlib.sha256(
            (FIXTURE_DIR / "figure.docx").read_bytes()
        ).hexdigest()
        figure_id, _, _ = _unit_ids(receipt)[figure_sha]
        for fixture, node, page in (
            ("derived_scanned.json", document_id, 1),
            ("derived_figure.json", figure_id, 2),
        ):
            await _send(client, _derived_batch(connector, fixture, node, page))

        assert (await client.nodes.properties(document_id) or {})[
            "text_state"
        ] == "derived"

        async def _derived() -> list[dict[str, Any]]:
            found = []
            for atom, _ in await client.nodes.list_by_label("KnowledgeAtom", 0):
                props = await client.nodes.properties(atom) or {}
                if props.get("derived") and await client.edges.properties(
                    atom, document_id
                ):
                    found.append(props)
            return found

        derived = await _derived()
        assert derived
        assert all(props["model_id"] and props["derived_blob"] for props in derived)

        # The unchanged document sent again keeps them.
        await _ingest_visual(client, connector, 3, 2)
        assert len(await _derived()) == len(derived)
    finally:
        await _close(client, graph)
