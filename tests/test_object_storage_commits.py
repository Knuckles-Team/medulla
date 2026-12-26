"""MEDULLA-OBJECT-STORAGE-BACKEND-R003.1: the ack follows the `HEAD` update.

The engine is killed between the segment upload and the `HEAD` update, then
restarted on the same local directory and the same root. Every acked write is
present and the unacked write is absent."""

from __future__ import annotations

import contextlib
import json
import threading
import time
from pathlib import Path

import pytest
from _loopback_object_store import (
    AUTH_SECRET,
    LoopbackObjectStore,
    request_context,
    spawn_object_store_engine,
)

from medulla.client import SyncMedullaClient

pytestmark = [pytest.mark.no_engine, pytest.mark.engine_feature("object-store")]

ROOT = "eg-commit-root"


@pytest.mark.spec("MEDULLA-OBJECT-STORAGE-BACKEND-R003.1")
def test_ack_follows_head_update(tmp_path: Path) -> None:
    acked = [f"a{index:02d}" for index in range(5)]
    persist = tmp_path / "persist"
    store = LoopbackObjectStore()
    try:
        with spawn_object_store_engine(
            tmp_path / "first", persist, store, ROOT
        ) as engine:
            for index, name in enumerate(acked):
                engine.nodes.add(name, {"i": index})
            hold = store.hold_head_update()
            outcome: dict[str, object] = {}

            def add_unacked() -> None:
                try:
                    engine.nodes.add("unacked", {"i": 99})
                    outcome["acked"] = True
                except Exception as error:  # the engine is killed under it
                    outcome["error"] = error

            writer = threading.Thread(target=add_unacked, daemon=True)
            writer.start()
            assert hold.reached.wait(timeout=60), (
                "the commit never reached the HEAD fence"
            )
            # The segment and the next manifest are in the root; HEAD is not advanced.
            head = json.loads(store.get(hold.key))
            graph_dir = hold.key.removesuffix("HEAD")
            manifests = store.keys(f"{graph_dir}manifests/")
            assert len(manifests) == head["version"] + 2, (
                "the unacked manifest is not published"
            )
            store.kill_engine()
            hold.release()
            writer.join(timeout=60)
            assert "acked" not in outcome, "the commit was acked before the HEAD update"

        with spawn_object_store_engine(
            tmp_path / "second", persist, store, ROOT, reopened=True
        ) as engine:
            for index, name in enumerate(acked):
                properties = engine.nodes.properties(name)
                assert properties is not None, (
                    f"{name} was acked and is missing after the kill"
                )
                assert properties["i"] == index
            assert engine.nodes.properties("unacked") is None
    finally:
        store.stop()


@pytest.mark.spec("MEDULLA-OBJECT-STORAGE-BACKEND-R003.3")
def test_a_read_of_a_graph_with_a_long_name_is_audited(tmp_path: Path) -> None:
    """The audit chain of a long graph name has a digest as its durable key."""
    store = LoopbackObjectStore()
    try:
        with spawn_object_store_engine(
            tmp_path / "engine", tmp_path / "persist", store, ROOT
        ) as engine:
            for name in ("short", "g" * 185):
                engine.tenants.create(name)
                graph = SyncMedullaClient.connect(
                    socket_path=str(tmp_path / "engine" / "engine.sock"),
                    auth_secret=AUTH_SECRET,
                    verified_context=request_context(),
                    graph_name=name,
                )
                with contextlib.closing(graph):
                    graph.nodes.add("n", {"i": 1})
                    graph.query.uql("MATCH (:KnowledgeUnit)")
                    deadline = time.monotonic() + 30
                    while not graph.admin.audit_verify()["read_entries"]:
                        assert time.monotonic() < deadline, f"no audit line: {name}"
                        time.sleep(0.1)
            warmups = engine.health()["readiness"].get("warmups", [])
            assert "audit_chain" not in [entry["name"] for entry in warmups]
    finally:
        store.stop()
