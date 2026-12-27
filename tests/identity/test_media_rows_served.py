"""MEDULLA-IDENTITY-R760.10: only the media runtime writes the rows of its records.

Every other way to write a row or an edge is tried on a stored media row and on an
id of the same form that the graph does not hold. The stored rows decide, not the
text of an answer: some ways cannot name such an id at all.
"""

from __future__ import annotations

import os
import sys
import uuid
from collections.abc import Callable, Iterator
from functools import partial
from pathlib import Path
from typing import NamedTuple

import msgpack
import pytest
from conftest import (
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    bootstrap_context,
    register_commons_agents,
    request_context,
    spawn_one_engine,
)

from identity._write_paths import (
    CHANGES,
    CREATES,
    CREATES_ONLY,
    EDGES,
    MERGES,
    REMOVALS,
    RefusedInAnswer,
    Target,
)
from medulla.client import EngineResponseError, SyncMedullaClient

sys.path.insert(
    0, os.path.join(os.path.dirname(__file__), os.pardir, "release_campaigns")
)
import campaign_multimodal as media

pytestmark = pytest.mark.spec("MEDULLA-IDENTITY-R760.10")

SECRET = "test-medulla-secret"  # sanitizer:ignore synthetic
PREFIX = "__eg_internal_served_"

ROWS = {**CREATES, **CREATES_ONLY, **CHANGES, **MERGES, **REMOVALS}


class Stored(NamedTuple):
    """An engine whose graph holds one media record and two plain rows."""

    system: SyncMedullaClient
    member: SyncMedullaClient
    connect: Callable[..., SyncMedullaClient]
    graph: str


def _connect(socket_path: str, graph: str, context) -> SyncMedullaClient:
    return SyncMedullaClient.connect(
        socket_path=socket_path,
        auth_secret=SECRET,
        graph_name=graph,
        verified_context=context,
    )


def _image(client: SyncMedullaClient) -> dict:
    return msgpack.unpackb(client.lifecycle.to_msgpack(), raw=False)


def _media_rows(client: SyncMedullaClient) -> dict[str, bytes]:
    """The media rows of the graph as they are stored."""
    return {
        node: bytes(blob)
        for node, blob in _image(client)["nodes"]
        if node.startswith(PREFIX)
    }


def _records(client: SyncMedullaClient) -> int:
    return len(client.modalities.query("document")["records"])


@pytest.fixture(scope="module")
def stored(tmp_path_factory: pytest.TempPathFactory) -> Iterator[Stored]:
    graph = f"media-{uuid.uuid4().hex[:8]}"
    member_id = f"usr:m-{uuid.uuid4().hex}"
    folder: Path = tmp_path_factory.mktemp("media-rows")
    clients: list[SyncMedullaClient] = []
    with spawn_one_engine(folder, {"MEDULLA_ENCRYPTION_KEY": "k" * 32}) as engine:

        def connect(name: str, context) -> SyncMedullaClient:
            clients.append(_connect(engine.socket_path, name, context))
            return clients[-1]

        try:
            connect(
                "__commons__", bootstrap_context()
            ).consensus.bootstrap_system_identity(
                agent_id=TEST_AGENT_ID,
                signer_id=TEST_AGENT_ID,
                signer_key=TEST_SIGNER_KEY,
            )
            commons = connect("__commons__", request_context())
            commons.tenants.create(graph)
            register_commons_agents(
                member_id,
                socket_path=engine.socket_path,
                auth_secret=SECRET,
                graph=graph,
            )
            system = connect(graph, request_context())
            member = connect(graph, request_context(agent_id=member_id))
            source = media._sources()["document"][0]
            bundle, occurrence = media._bundle(
                system.modalities.authority(), "document", source, version=1
            )
            system.modalities.ingest(
                "document",
                idempotency_ref=media._opaque("idempotency", "document", 1, "key"),
                target_occurrence_id=occurrence,
                bundle_msgpack=media._packed(bundle),
                source_bytes=source,
            )
            for node in ("open-x", "open-y"):
                system.nodes.add(node, {"text": "open", "_shared_scope": "org"})
            assert _media_rows(system) and _records(system) == 1
            yield Stored(system, member, connect, graph)
        finally:
            for client in clients:
                client.close()


def _tried(write: Callable[[], object]) -> None:
    try:
        write()
    except (EngineResponseError, RefusedInAnswer):
        pass


@pytest.mark.parametrize("who", ["system", "member"])
@pytest.mark.parametrize("way", sorted(ROWS))
def test_no_other_write_touches_a_media_row(stored: Stored, who: str, way: str) -> None:
    client = getattr(stored, who)
    before = _media_rows(stored.system)
    for node in (*before, f"{PREFIX}document_{uuid.uuid4().hex}"):
        _tried(partial(ROWS[way], client, Target(stored.graph, node, node)))
        assert _media_rows(stored.system) == before, node
    assert _records(stored.system) == 1


@pytest.mark.parametrize("who", ["system", "member"])
@pytest.mark.parametrize("way", sorted(EDGES))
def test_no_edge_reaches_a_media_row(stored: Stored, who: str, way: str) -> None:
    client = getattr(stored, who)
    before = _media_rows(stored.system)
    for node in (sorted(before)[0], f"{PREFIX}document_{uuid.uuid4().hex}"):
        for ends in ((node, "open-x"), ("open-x", node)):
            _tried(partial(EDGES[way], client, stored.graph, *ends, "open-x", "open-y"))
        assert _media_rows(stored.system) == before
        assert not any(
            node in (edge[0], edge[1]) for edge in _image(stored.system)["edges"]
        )


@pytest.mark.parametrize("who", ["system", "member"])
def test_the_refusal_names_the_reserved_id(stored: Stored, who: str) -> None:
    client = getattr(stored, who)
    for node in (sorted(_media_rows(stored.system))[0], f"{PREFIX}document_none"):
        with pytest.raises(EngineResponseError, match="reserved for media records"):
            client.nodes.add(node, {"text": "changed"})


def test_an_import_brings_media_rows_and_replaces_none(stored: Stored) -> None:
    image = _image(stored.system)
    payload = msgpack.packb(image, use_bin_type=True)
    before = _media_rows(stored.system)
    copy = f"copy-{uuid.uuid4().hex[:8]}"
    stored.connect("__commons__", request_context()).tenants.create(copy)
    target = stored.connect(copy, request_context())
    # A graph without media records takes the rows of the image as they are.
    target.lifecycle.from_msgpack(payload)
    assert _media_rows(target) == before
    without = {
        **image,
        "nodes": [row for row in image["nodes"] if not row[0].startswith(PREFIX)],
    }
    with pytest.raises(EngineResponseError, match="reserved for media records"):
        target.lifecycle.from_msgpack(msgpack.packb(without, use_bin_type=True))
    assert _media_rows(target) == before
    # The whole graph may be cleared, and its records go with it.
    target.graph.clear()
    assert _media_rows(target) == {}
