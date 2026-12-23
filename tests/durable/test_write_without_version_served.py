"""MEDULLA-DURABLE-KERNEL-R031.6 served proof: a write that commits no version of the
graph leaves the graph open for every later write."""

from __future__ import annotations

import time
from pathlib import Path

import pytest

from tests.durable.test_competing_writes_served import (
    DIMENSION,
    _bootstrap,
    _connect,
    _create_edit,
    _send,
)
from tests.identity.test_share_restart_served import _engine

pytestmark = pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R031.6")


def test_an_edge_index_leaves_the_graph_open_for_checked_writes(tmp_path: Path) -> None:
    with _engine(tmp_path) as socket_path:
        _bootstrap(socket_path)
        client = _connect(socket_path)
        client.nodes.add(DIMENSION, {"type": "HarnessDimension"})
        for turn in range(3):
            definition = {
                "name": f"notes_{turn}",
                "property": "note",
                "kind": {"family": "text"},
                "purpose": "search",
            }
            op = {"op": "create", "definition": definition}
            _send(client, "EdgeIndex", {"op": op})
            _create_edit(client, f"after-index-{turn}", "")
            client.nodes.add(f"after-index-{turn}", {"turn": turn})
        _send(client, "EdgeIndex", {"op": {"op": "drop", "name": "notes_0"}})
        _create_edit(client, "after-drop", "")
        client.close()


def test_a_decay_sweep_leaves_the_graph_open_for_checked_writes(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("GRAPH_SERVICE_DECAY_INTERVAL", "1")
    monkeypatch.setenv("GRAPH_SERVICE_DECAY_HALF_LIFE", "60")
    with _engine(tmp_path) as socket_path:
        _bootstrap(socket_path)
        client = _connect(socket_path)
        client.nodes.add(DIMENSION, {"type": "HarnessDimension"})
        client.nodes.add("fades", {"confidence": 1.0, "last_access": 1})
        deadline = time.monotonic() + 30
        while client.nodes.properties("fades")["confidence"] > 0.5:
            assert time.monotonic() < deadline, "no sweep reached the node"
            time.sleep(0.2)
        _create_edit(client, "after-decay", "")
        client.nodes.add("after-decay", {"turn": 1})
        client.close()
