"""MEDULLA-FEDERATED-QUERY-R747.7: an import stands on the graph of its commit.

A staged import copies the graph, builds the new rows and commits them later. Another
writer changes the graph in between: it changes a field, sets a marking, takes a sharing
back, removes a row, or withdraws the right of the importer. Every write the engine
acknowledged is in the graph afterwards, and a refused import has written nothing.
"""

from __future__ import annotations

import asyncio
import hashlib
import threading
import time
import uuid
from collections.abc import Callable

import msgpack
import pytest
from conftest import register_commons_agents, request_context
from identity.row_sight_setup import register_marking

from medulla.client import SyncMedullaClient
from medulla.generated import graph as graph_gen

pytestmark = [
    pytest.mark.no_engine,  # The test owns an engine of its own.
    pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R747.7"),
]

GRAPH = "__commons__"
MEDIA = "application/n-triples"
ROWS = 200
FILL = 60_000
MARKING = "import-overlap"
IMPORTER = "agent:overlap-importer"
# The import copies the graph in this time, so a write after it falls behind the copy.
HEAD_START = 0.3
KINDS = ("field", "marking", "sharing", "removal")
MODES = ("merge", "replace")


def _row(at: int) -> str:
    return f"<http://ex/row{at}>"


def _connect(socket_path: str, agent: str | None = None) -> SyncMedullaClient:
    context = request_context(agent_id=agent) if agent else request_context()
    return SyncMedullaClient.connect(
        socket_path=socket_path,
        auth_secret="test-medulla-secret",
        verified_context=context,
    )


def _run(client: SyncMedullaClient, coroutine) -> object:
    return asyncio.run_coroutine_threadsafe(coroutine, client._loop).result()


def _body() -> list[bytes]:
    """New rows, and one new value for each row the other writer changes."""
    known = [f'{_row(at)} <http://ex/new> "imported" .\n' for at in range(ROWS)]
    fill = [f'<http://ex/fill{at}> <http://ex/p> "{at}" .\n' for at in range(FILL)]
    lines = known + fill
    return [
        "".join(lines[at : at + 8000]).encode() for at in range(0, len(lines), 8000)
    ]


def _write(client: SyncMedullaClient, at: int, kind: str) -> None:
    if kind == "removal":
        client.nodes.remove(_row(at))
        return
    updates = {
        "field": {"touched": at},
        "marking": {"_markings": [MARKING]},
        "sharing": {"_shared_scope": "private"},
    }[kind]
    assert client.nodes.compare_and_set(_row(at), {}, updates)


def _holds(client: SyncMedullaClient, at: int, kind: str) -> bool:
    row = client.nodes.properties(_row(at)) or {}
    if kind == "removal":  # the import names it, so it may make it again
        return "kept" not in row
    if kind == "marking":  # without the marking a reader learns its name only
        return row == {"_missing_markings": [MARKING], "_redacted": True}
    if kind == "field":
        return row.get("touched") == at
    return row.get("_shared_scope") == "private"


def _stage(client: SyncMedullaClient, mode: str) -> dict[str, object]:
    body, stage = _body(), uuid.uuid4().hex
    for seq, piece in enumerate(body):
        chunk = {"stage_id": stage, "seq": seq, "media_type": MEDIA, "body": piece}
        _run(client, graph_gen.send_rdf_stage_chunk(client._client, chunk, GRAPH))
    return {
        "stage_id": stage,
        "graph": GRAPH,
        "mode": mode,
        "chunk_count": len(body),
        "sha256": hashlib.sha256(b"".join(body)).hexdigest(),
    }


class _Import:
    """One staged import whose commit runs beside the test."""

    def __init__(self, socket_path: str, mode: str, agent: str | None = None) -> None:
        self.answer = ""
        self._client = _connect(socket_path, agent)
        commit = _stage(self._client, mode)

        def load() -> None:
            try:
                sent = graph_gen.send_rdf_stage_commit(
                    self._client._client, commit, GRAPH
                )
                _run(self._client, sent)
                self.answer = "landed"
            except Exception as error:  # a named refusal is an answer
                self.answer = str(error)

        self._thread = threading.Thread(target=load, daemon=True)
        self._thread.start()

    @property
    def running(self) -> bool:
        return self._thread.is_alive()

    def end(self) -> str:
        self._thread.join(timeout=300)
        assert not self.running, "the import did not end"
        self._client.close()
        return self.answer


def _seed(system: SyncMedullaClient) -> None:
    register_marking(system, MARKING)
    for at in range(ROWS):
        row = {"type": "Thing", "_shared_scope": "org", "kept": "kept"}
        system.nodes.add(_row(at), row)


def _write_beside(
    load: _Import, write: Callable[[int], None], count: int = ROWS
) -> list[int]:
    """Write until the import has answered; the writes the engine acknowledged."""
    time.sleep(HEAD_START)
    written = []
    for at in range(count):
        if not load.running:
            break
        try:
            write(at)
        except Exception as error:
            if "GRAPH_IMPORTING" in str(
                error
            ):  # nothing was written, so it comes again
                time.sleep(0.05)
                continue
            # A replace that has landed takes the registered marking with it.
            assert load.end() == "landed"
            break
        written.append(at)
    return written


def _nothing_imported(system: SyncMedullaClient) -> bool:
    return system.nodes.properties("<http://ex/fill0>") is None


@pytest.mark.parametrize("run", range(3))
@pytest.mark.parametrize("mode", MODES)
@pytest.mark.parametrize("kind", KINDS)
def test_every_write_beside_an_import_is_kept(
    small_frame_engine, kind, mode, run
) -> None:
    system, _, socket_path = small_frame_engine
    _seed(system)
    load = _Import(socket_path, mode)
    written = _write_beside(load, lambda at: _write(system, at, kind))
    answer = load.end()
    lost = [at for at in written if not _holds(system, at, kind)]
    print(
        "import:", mode, kind, answer[:90], "writes:", len(written), "lost:", len(lost)
    )
    assert written, "no write overlapped the import"
    assert not lost, (answer, len(written), lost)
    if answer == "landed":
        return
    assert _nothing_imported(system), answer
    if kind == "marking" and mode == "merge":
        # The importer does not hold the marking, so it writes the marked row no more.
        # Nothing was imported and, as checked above, every marking still stands.
        hidden = f"INVALID_ARGUMENT: node '{_row(0)}' does not exist"
        if answer == hidden:
            return
    assert answer.startswith("WRITE_CONFLICT") and "import again" in answer, answer


def test_a_merge_lands_beside_writes_to_other_rows(small_frame_engine) -> None:
    system, _, socket_path = small_frame_engine
    _seed(system)
    load = _Import(socket_path, "merge")

    def write(at: int) -> None:
        system.nodes.add(f"other{at}", {"type": "Thing", "at": at})

    written = _write_beside(load, write, 100_000)
    assert load.end() == "landed"
    assert written, "no write overlapped the import"
    for at in written:
        assert system.nodes.properties(f"other{at}")["at"] == at
    imported = system.nodes.properties(_row(0))
    assert imported["kept"] == "kept" and "imported" in str(imported)
    assert not _nothing_imported(system)


@pytest.mark.parametrize("mode", MODES)
def test_an_import_needs_its_right_when_it_commits(small_frame_engine, mode) -> None:
    system, _, socket_path = small_frame_engine
    register_commons_agents(
        IMPORTER, socket_path=socket_path, auth_secret="test-medulla-secret"
    )
    load = _Import(socket_path, mode, IMPORTER)
    time.sleep(HEAD_START)
    removed = system.rbac.remove_grant("commons-access", {"Graph": GRAPH}, "Write")
    assert removed == {"removed": True}
    assert load.running, "the import ended before its right was withdrawn"
    answer = load.end()
    print("import:", mode, "right withdrawn:", answer[:90])
    assert "FORBIDDEN" in answer or "ACCESS_DENIED" in answer, answer
    assert _nothing_imported(system)


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R747.10")
@pytest.mark.parametrize("mode", MODES)
def test_a_writer_that_meets_an_import_is_told_at_once(
    small_frame_engine, mode
) -> None:
    system, _, socket_path = small_frame_engine
    _seed(system)
    system.tenants.create("beside")
    packed = msgpack.packb({"type": "Thing"})

    def add(name: str, graph: str) -> None:
        fields = {"node_id": name, "properties_msgpack": packed}
        _run(system, graph_gen.send_add_node(system._client, fields, graph))

    load = _Import(socket_path, mode)
    time.sleep(HEAD_START)
    refused: list[str] = []
    longest, at = 0.0, 0
    while load.running:
        at += 1
        began = time.monotonic()
        try:
            if mode == "replace" and not refused:
                # A write before the import would end it (WRITE_CONFLICT), so this one
                # finds another value and changes nothing.
                changed = system.nodes.compare_and_set(
                    _row(1), {"kept": "another"}, {"kept": "changed"}
                )
                assert not changed
            else:
                add(f"same{at}", GRAPH)
        except Exception as error:
            text = str(error)
            assert "GRAPH_IMPORTING" in text and "nothing was written" in text, text
            refused.append(f"same{at}")
        else:
            continue  # the import was not in its transaction
        add(f"other{at}", "beside")  # another graph is not closed
        longest = max(longest, time.monotonic() - began)
        if load.running:  # a reader sees the graph of before or the whole new one
            row = system.nodes.properties(_row(0)) or {}
            assert "kept" in row or not _nothing_imported(system)
    answer = load.end()
    print("import:", mode, answer[:60], "refused:", len(refused), "longest:", longest)
    assert refused, "no write met the import"
    assert longest < 5, "a writer waited for the import"
    for name in refused:
        assert system.nodes.properties(name) is None, name
    add(refused[0], GRAPH)
    assert system.nodes.properties(refused[0]) is not None
