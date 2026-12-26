"""MEDULLA-FEDERATED-QUERY-R747.5: one call writes a large RDF graph in ordered chunks.

Fake-client unit tests: the transport is a stub that records every request, so no engine
is needed.
"""

from __future__ import annotations

import hashlib
from pathlib import Path
from typing import Any

import pytest

from medulla.client import _HEAVY_RPC_METHODS, MedullaClient, RdfClient

pytestmark = pytest.mark.no_engine


class _Stub(MedullaClient):
    def __init__(self) -> None:
        self.sent: list[tuple[str, dict[str, Any], str | None]] = []

    async def _send(
        self,
        method: str,
        params: dict[str, Any] | None = None,
        graph: str | None = None,
        *,
        idempotency_key: str | None = None,
    ) -> Any:
        assert params is not None
        self.sent.append((method, params, graph))
        if method == "RdfStageChunk":
            return {
                "stage_id": params["stage_id"],
                "chunks": params["seq"] + 1,
                "bytes": 0,
            }
        return {
            "operations": 1,
            "inserted": 7,
            "deleted": 0,
            "updated_graphs": 1,
            "created_graphs": 0,
            "request_sha256": "0" * 64,
        }


# spec: MEDULLA-FEDERATED-QUERY-R747.5
@pytest.mark.asyncio
async def test_chunks_carry_a_rising_seq_and_the_commit_carries_the_digest(
    tmp_path: Path,
) -> None:
    body = b"".join(b"<urn:s%d> <urn:p> <urn:o> .\n" % i for i in range(7))
    path = tmp_path / "graph.nt"
    path.write_bytes(body)
    stub = _Stub()

    report = await RdfClient(stub).add_triples_chunked(
        path, graph="g", media_type="application/n-triples", chunk_bytes=50
    )

    chunks = [params for method, params, _ in stub.sent if method == "RdfStageChunk"]
    commits = [params for method, params, _ in stub.sent if method == "RdfStageCommit"]
    assert [c["seq"] for c in chunks] == list(range(len(chunks)))
    assert len(chunks) == -(-len(body) // 50)
    assert all(len(c["body"]) == 50 for c in chunks[:-1])
    assert b"".join(c["body"] for c in chunks) == body
    assert len({c["stage_id"] for c in chunks}) == 1
    assert len(commits) == 1
    assert commits[0] == {
        "stage_id": chunks[0]["stage_id"],
        "graph": "g",
        "mode": "replace",
        "chunk_count": len(chunks),
        "sha256": hashlib.sha256(body).hexdigest(),
    }
    assert report == {"triples": 7, "multivalue": 0, "dropped_multivalue": 0}

    # An iterable of bytes is re-cut the same way.
    again = _Stub()
    await RdfClient(again).add_triples_chunked(
        [body[:13], body[13:]],
        graph="g",
        media_type="application/n-triples",
        chunk_bytes=50,
    )
    assert [m for m, _, _ in again.sent].count("RdfStageChunk") == len(chunks)


@pytest.mark.asyncio
async def test_a_chunk_size_above_the_server_bound_raises_before_any_send() -> None:
    stub = _Stub()
    with pytest.raises(ValueError, match="RDF_STAGE_CHUNK_TOO_LARGE"):
        await RdfClient(stub).add_triples_chunked(
            [b"x"], graph="g", media_type="text/turtle", chunk_bytes=33_554_433
        )
    assert stub.sent == []


@pytest.mark.parametrize("lost", [TimeoutError, ConnectionResetError])
@pytest.mark.asyncio
async def test_a_commit_without_an_answer_names_the_stage_to_ask_for(
    lost: type[OSError],
) -> None:
    class Unanswered(_Stub):
        async def _send(self, method: str, *args: Any, **kwargs: Any) -> Any:
            answer = await super()._send(method, *args, **kwargs)
            if method == "RdfStageCommit":
                raise lost("no answer")
            return answer

    stub = Unanswered()
    kind = TimeoutError if lost is TimeoutError else ConnectionError
    with pytest.raises(kind, match="the graph may be written") as raised:
        await RdfClient(stub).add_triples_chunked(
            [b"x"], graph="g", media_type="application/n-triples"
        )
    assert stub.sent[-1][1]["stage_id"] in str(raised.value)


def test_a_staged_commit_has_the_time_of_a_whole_graph_write() -> None:
    assert "RdfStageCommit" in _HEAVY_RPC_METHODS
