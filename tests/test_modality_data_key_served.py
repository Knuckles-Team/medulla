"""MEDULLA-UNIFIED-DATA-PLANE-R798: media records need a store with a data key.

The engine stores media only where the whole store is encrypted. The graph stays
readable over a restart in both cases.
"""

from __future__ import annotations

import os
import sys
import time
import uuid
from pathlib import Path

import pytest
from conftest import (
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    _start_engine,
    bootstrap_context,
    request_context,
    spawn_one_engine,
    stop_server,
    wait_for_server,
)

from medulla.client import EngineResponseError, SyncMedullaClient

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "release_campaigns"))
import campaign_multimodal as media

SECRET = "test-medulla-secret"  # sanitizer:ignore synthetic


def _client(
    socket_path: str, graph: str, context=None, secret: str = SECRET
) -> SyncMedullaClient:
    return SyncMedullaClient.connect(
        socket_path=socket_path,
        auth_secret=secret,
        graph_name=graph,
        verified_context=context or request_context(),
    )


def _ingest(client: SyncMedullaClient) -> None:
    source = media._sources()["document"][0]
    bundle, occurrence = media._bundle(
        client.modalities.authority(), "document", source, version=1
    )
    client.modalities.ingest(
        "document",
        idempotency_ref=media._opaque("idempotency", "document", 1, "key"),
        target_occurrence_id=occurrence,
        bundle_msgpack=media._packed(bundle),
        source_bytes=source,
    )


def _value_after_load(client: SyncMedullaClient, node: str) -> int:
    """The node's value, read again while the graph is still loading."""
    deadline = time.monotonic() + 15
    while True:
        try:
            return client.nodes.properties(node)["v"]
        except EngineResponseError:
            if time.monotonic() > deadline:
                raise
            time.sleep(0.2)


@pytest.mark.spec("MEDULLA-UNIFIED-DATA-PLANE-R798")
@pytest.mark.parametrize("key", ["", "k" * 32], ids=["without-key", "with-key"])
def test_a_media_record_is_refused_without_a_data_key(tmp_path: Path, key: str) -> None:
    graph = f"media-{uuid.uuid4().hex[:8]}"
    environment = {"MEDULLA_ENCRYPTION_KEY": key}
    with spawn_one_engine(tmp_path, environment) as engine:
        with _client(engine.socket_path, "__commons__", bootstrap_context()) as first:
            first.consensus.bootstrap_system_identity(
                agent_id=TEST_AGENT_ID,
                signer_id=TEST_AGENT_ID,
                signer_key=TEST_SIGNER_KEY,
            )
        with _client(engine.socket_path, "__commons__") as commons:
            commons.tenants.create(graph)
        with _client(engine.socket_path, graph) as client:
            client.nodes.add("plain", {"v": 7})
            if key:
                _ingest(client)
            else:
                with pytest.raises(
                    EngineResponseError, match="MODALITY_DATA_KEY_REQUIRED"
                ) as refused:
                    _ingest(client)
                assert "MEDULLA_ENCRYPTION_KEY" in str(refused.value)
            assert len(client.modalities.query("document")["records"]) == bool(key)

    with spawn_one_engine(tmp_path, environment) as engine:
        with _client(engine.socket_path, graph) as client:
            assert _value_after_load(client, "plain") == 7
            assert len(client.modalities.query("document")["records"]) == bool(key)


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R938")
@pytest.mark.parametrize("changed", ["secret", "policy"])
def test_media_records_outlive_the_secret_of_the_sign_in(
    tmp_path: Path, changed: str
) -> None:
    environment = {"MEDULLA_ENCRYPTION_KEY": "k" * 32}
    with spawn_one_engine(tmp_path, environment) as engine:
        with _client(engine.socket_path, "__commons__", bootstrap_context()) as first:
            first.consensus.bootstrap_system_identity(
                agent_id=TEST_AGENT_ID,
                signer_id=TEST_AGENT_ID,
                signer_key=TEST_SIGNER_KEY,
            )
        with _client(engine.socket_path, "__commons__") as client:
            _ingest(client)
            before = client.modalities.query("document")["records"]
    assert len(before) == 1

    secret, context = SECRET, request_context()
    if changed == "secret":
        secret = environment["GRAPH_SERVICE_AUTH_SECRET"] = "another-test-secret"
    else:
        policy = environment["MEDULLA_POLICY_VERSION"] = "policy:next"
        context["policy_version"] = policy
    process, socket_path, log_path = _start_engine(tmp_path, "solo", environment)
    try:
        wait_for_server(process, socket_path, name="engine solo", log_path=log_path)
        with _client(socket_path, "__commons__", context, secret) as client:
            assert client.modalities.query("document")["records"] == before
    finally:
        stop_server(process, name="engine solo", log_path=log_path)
