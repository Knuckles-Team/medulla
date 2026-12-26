"""MEDULLA-FEDERATED-QUERY-R747 served proof: a graph larger than 256 MiB commits
atomically through a small request frame.

The engine runs with a 1 MiB request frame cap. A graph of more than 256 MiB of
N-Triples goes in with ``add_triples_chunked``; the payload streams from a generator and
is never held whole. While the commit runs a second client reads the triple count in
a loop, and every answer is the old count or the new one. The server's peak resident
memory (``VmHWM``) is read before the write and after it: the peak growth stays within
the growth that remains after the commit plus 25 percent of the payload. A corrupt
chunk and a gap each refuse with their code and leave the graph unchanged.
"""

from __future__ import annotations

import asyncio
import hashlib
import threading
import uuid
from collections.abc import Iterator
from pathlib import Path

import pytest
from conftest import request_context

from medulla.client import SyncMedullaClient
from medulla.generated import graph as graph_gen

pytestmark = [
    pytest.mark.no_engine,  # The test owns an engine with a 1 MiB frame cap.
    pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R747"),
    pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R747.6"),
]

MEDIA = "application/n-triples"
COUNT = "SELECT (COUNT(*) AS ?n) WHERE { ?s ?p ?o }"
PAYLOAD_BYTES = 257 * 1024 * 1024
CHUNK_BYTES = 512 * 1024
LINES_PER_PIECE = 4096


def _lines(prefix: str, start: int, stop: int) -> bytes:
    return b"".join(
        b'<http://ex/%s%d> <http://ex/p> "value %d padded to make the line long" .\n'
        % (prefix.encode(), i, i)
        for i in range(start, stop)
    )


def _payload(size: int) -> Iterator[bytes]:
    """The N-Triples body in pieces, until it holds at least ``size`` bytes."""
    sent = 0
    index = 0
    while sent < size:
        piece = _lines("s", index, index + LINES_PER_PIECE)
        index += LINES_PER_PIECE
        sent += len(piece)
        yield piece


def _count(client: SyncMedullaClient) -> int:
    term = client.rdf.sparql(COUNT).rows[0][0]
    assert term is not None
    return int(term.value)


def _peak_kib(pid: int) -> int:
    """The server's peak resident memory (``VmHWM``) in KiB."""
    for line in Path(f"/proc/{pid}/status").read_text().splitlines():
        if line.startswith("VmHWM:"):
            return int(line.split()[1])
    raise AssertionError("VmHWM is not reported for the server")


def _resident_kib(pid: int) -> int:
    for line in Path(f"/proc/{pid}/status").read_text().splitlines():
        if line.startswith("VmRSS:"):
            return int(line.split()[1])
    raise AssertionError("VmRSS is not reported for the server")


def _run(client: SyncMedullaClient, coroutine) -> object:
    return asyncio.run_coroutine_threadsafe(coroutine, client._loop).result()


def _stage(client: SyncMedullaClient, stage_id: str, seq: int, body: bytes) -> None:
    _run(
        client,
        graph_gen.send_rdf_stage_chunk(
            client._client,
            {"stage_id": stage_id, "seq": seq, "media_type": MEDIA, "body": body},
            "__commons__",
        ),
    )


def _commit(client: SyncMedullaClient, stage_id: str, count: int, digest: str) -> None:
    _run(
        client,
        graph_gen.send_rdf_stage_commit(
            client._client,
            {
                "stage_id": stage_id,
                "graph": "__commons__",
                "mode": "replace",
                "chunk_count": count,
                "sha256": digest,
            },
            "__commons__",
        ),
    )


class _Reader(threading.Thread):
    """Reads the triple count in a loop through its own connection."""

    def __init__(self, client: SyncMedullaClient) -> None:
        super().__init__(daemon=True)
        self.client = client
        self.stop = threading.Event()
        self.seen: list[int] = []
        self.failure: BaseException | None = None

    def run(self) -> None:
        try:
            while not self.stop.is_set():
                self.seen.append(_count(self.client))
        except BaseException as error:  # reported by the test thread
            self.failure = error


def test_a_graph_larger_than_one_frame_commits_atomically(
    small_frame_engine, tmp_path
) -> None:
    """Verifies MEDULLA-FEDERATED-QUERY-R747.6: more than 256 MiB over a 1 MiB frame
    cap commits once, every concurrent read is the old or the new count, the memory
    bound holds, and a corrupt chunk or a gap refuses and leaves the graph unchanged."""
    client, pid, socket_path = small_frame_engine
    before_count = _count(client)
    before_peak = _peak_kib(pid)

    reader_client = SyncMedullaClient.connect(
        socket_path=socket_path,
        auth_secret="test-medulla-secret",
        verified_context=request_context(),
    )
    reader = _Reader(reader_client)
    reader.start()
    try:
        report = client.rdf.add_triples_chunked(
            _payload(PAYLOAD_BYTES),
            graph="__commons__",
            media_type=MEDIA,
            chunk_bytes=CHUNK_BYTES,
        )
    finally:
        reader.stop.set()
        reader.join(timeout=120)
        reader_client.close()
    assert reader.failure is None, reader.failure
    loaded = report["triples"]
    assert loaded > 0

    after_count = _count(client)
    assert after_count == loaded
    assert set(reader.seen) <= {before_count, loaded}, sorted(set(reader.seen))

    peak_growth = _peak_kib(pid) - before_peak
    resident_growth = _resident_kib(pid) - before_peak
    bound = max(resident_growth, 0) + (PAYLOAD_BYTES // 1024) // 4
    assert peak_growth <= bound, (peak_growth, resident_growth, bound)


def test_a_corrupt_chunk_and_a_gap_leave_the_graph_as_it_was(
    small_frame_engine,
) -> None:
    """Verifies the refusals of MEDULLA-FEDERATED-QUERY-R747.6."""
    client, _, _ = small_frame_engine
    held = _count(client)
    # One chunk corrupted after the digest was taken: nothing moves.
    other = _lines("other", 0, 10)
    stage = uuid.uuid4().hex
    _stage(client, stage, 0, other)
    with pytest.raises(Exception, match="RDF_STAGE_DIGEST_MISMATCH"):
        _commit(client, stage, 1, hashlib.sha256(other + b"x").hexdigest())
    assert _count(client) == held

    # A gap: chunk 2 after one chunk held.
    stage = uuid.uuid4().hex
    _stage(client, stage, 0, other)
    with pytest.raises(Exception, match="RDF_STAGE_SEQUENCE_GAP"):
        _stage(client, stage, 2, other)
    assert _count(client) == held
