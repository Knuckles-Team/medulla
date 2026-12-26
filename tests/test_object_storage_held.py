"""MEDULLA-DURABLE-KERNEL-R862.26: a held engine leaves a shared object root alone.

A copy of a data directory starts beside the object root of its source. It writes
nothing there before its release, and it is released only if the source did not go
on.
"""

from __future__ import annotations

import json
import os
import subprocess
from pathlib import Path

import pytest
from _loopback_object_store import (
    LoopbackObjectStore,
    _server_command,
    spawn_object_store_engine,
)
from test_store_copy_restore import BACKUP_ROOT_ENV

from medulla.client import EngineResponseError

pytestmark = [pytest.mark.no_engine, pytest.mark.engine_feature("object-store")]

ROOT = "eg-held-root"
# The key that `spawn_object_store_engine` gives an engine without one of its own.
ENCRYPTION_KEY = "test-medulla-encryption-key"


def _copy(source: Path, copy: Path) -> None:
    copy.mkdir()
    subprocess.run(
        ["cp", "-a", str(source / "persist"), str(copy / "persist")], check=True
    )
    rebound = subprocess.run(
        _server_command(
            "store-upgrade",
            "rebind",
            str(copy / "persist"),
            "--copied-from",
            str(source / "persist"),
            "--confirm",
        ),
        capture_output=True,
        text=True,
        check=False,
    )
    assert rebound.returncode == 0, rebound.stdout + rebound.stderr


def _objects(store: LoopbackObjectStore) -> dict[str, bytes]:
    return {key: store.get(key) for key in store.keys("")}


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R862.26")
def test_a_held_copy_leaves_the_root_alone_and_takes_it_over_or_is_refused(
    tmp_path: Path,
) -> None:
    source, first, second = (tmp_path / name for name in ("source", "first", "second"))
    with LoopbackObjectStore() as store:
        with spawn_object_store_engine(
            source, source / "persist", store, ROOT
        ) as engine:
            for index in range(5):
                engine.nodes.add(f"n{index}", {"i": index})
        for copy in (first, second):
            _copy(source, copy)
        before = _objects(store)

        for _restart in range(2):
            with spawn_object_store_engine(
                first, first / "persist", store, ROOT, reopened=True
            ) as engine:
                assert engine.nodes.properties("n4")["i"] == 4
                with pytest.raises(EngineResponseError, match="ENGINE_HELD"):
                    engine.nodes.add("while-held", {"i": 9})
                assert _objects(store) == before, "nothing was written to the root"
                waits = engine.admin.release_hold()
                assert waits["held"] and waits["object_root_moved"] == [], waits

        with spawn_object_store_engine(
            first, first / "persist", store, ROOT, reopened=True
        ) as engine:
            assert engine.admin.release_hold(execute=True)["released"]
            engine.nodes.add("after-release", {"i": 5})
        with spawn_object_store_engine(
            first, first / "persist", store, ROOT, reopened=True
        ) as engine:
            assert engine.nodes.properties("after-release")["i"] == 5

        # The first copy went on, so the second one can not take the root over.
        before = _objects(store)
        with spawn_object_store_engine(
            second, second / "persist", store, ROOT, reopened=True
        ) as engine:
            assert engine.admin.release_hold()["object_root_moved"]
            with pytest.raises(EngineResponseError, match="OBJECT_PUBLISH_STALE"):
                engine.admin.release_hold(execute=True)
            assert engine.admin.release_hold()["held"]
        assert _objects(store) == before

        # An empty root of its own takes the content of the copy.
        with spawn_object_store_engine(
            second, second / "persist", store, f"{ROOT}-own", reopened=True
        ) as engine:
            assert engine.admin.release_hold(execute=True)["released"]
            engine.nodes.add("on-its-own", {"i": 6})
        fresh = tmp_path / "fresh"
        with spawn_object_store_engine(
            fresh, fresh / "persist", store, f"{ROOT}-own"
        ) as engine:
            assert engine.nodes.properties("n4")["i"] == 4
            assert engine.nodes.properties("on-its-own")["i"] == 6
        assert _objects(store).items() >= before.items()


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R862.26")
def test_a_restored_bundle_takes_the_root_over_only_if_the_source_wrote_nothing_since(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    source, bundles = tmp_path / "source", tmp_path / "bundles"
    bundles.mkdir(mode=0o700)
    monkeypatch.setenv(BACKUP_ROOT_ENV, str(bundles))
    with LoopbackObjectStore() as store:
        for bundle, writes_after, reopened in (("a", True, False), ("b", False, True)):
            with spawn_object_store_engine(
                source, source / "persist", store, ROOT, reopened=reopened
            ) as engine:
                engine.nodes.add(f"in-{bundle}", {"i": 1})
                engine.admin.backup(bundle)
                if writes_after:
                    engine.nodes.add("after-the-backup", {"i": 2})

            restored = tmp_path / bundle
            (restored / "persist").mkdir(parents=True)
            manifest = json.loads((bundles / bundle / "MANIFEST.json").read_text())
            done = subprocess.run(
                _server_command(
                    "restore",
                    "--bundle",
                    str(bundles / bundle),
                    "--persist-dir",
                    str(restored / "persist"),
                    "--shards",
                    str(manifest["shard_count"]),
                ),
                env={**os.environ, "MEDULLA_ENCRYPTION_KEY": ENCRYPTION_KEY},
                capture_output=True,
                text=True,
                check=False,
            )
            assert done.returncode == 0, done.stdout + done.stderr
            before = _objects(store)
            with spawn_object_store_engine(
                restored, restored / "persist", store, ROOT, reopened=True
            ) as engine:
                assert engine.nodes.properties(f"in-{bundle}")["i"] == 1
                moved = engine.admin.release_hold()["object_root_moved"]
                assert bool(moved) == writes_after, moved
                if writes_after:
                    with pytest.raises(EngineResponseError, match="PUBLISH_STALE"):
                        engine.admin.release_hold(execute=True)
                    assert _objects(store) == before
                else:
                    assert engine.admin.release_hold(execute=True)["released"]
                    engine.nodes.add("after-the-release", {"i": 3})
        with spawn_object_store_engine(
            tmp_path / "fresh", tmp_path / "fresh" / "persist", store, ROOT
        ) as engine:
            for node in ("in-a", "after-the-backup", "in-b", "after-the-release"):
                assert engine.nodes.properties(node), node
