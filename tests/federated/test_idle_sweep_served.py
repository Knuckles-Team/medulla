"""MEDULLA-DURABLE-KERNEL-R031.5 served proof: no sweep refuses a write.

The sweeps of this engine run every second. New graphs are written from the moment they
exist, by one writer alone, so nothing but a sweep can move a version in between.
"""

from __future__ import annotations

import contextlib
import os
import time
import uuid

import pytest
from conftest import request_context

from medulla.client import EngineResponseError, SyncMedullaClient

SECONDS = 12


@pytest.fixture(scope="module")
def engine_env() -> dict[str, str]:
    return {"MEDULLA_CAPACITY_SWEEP_SECS": "1", "MEDULLA_DOWNTIME_TICK_SECS": "1"}


def _client(graph: str | None = None) -> SyncMedullaClient:
    named = {"graph_name": graph} if graph else {}
    return SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(),
        **named,
    )


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R031.5")
def test_no_sweep_moves_the_version_of_a_graph_it_leaves_as_it_is() -> None:
    written, refused = 0, []
    end = time.monotonic() + SECONDS
    with contextlib.closing(_client()) as creator:
        while time.monotonic() < end:
            graph = f"sweep-{uuid.uuid4().hex[:8]}"
            creator.tenants.create(graph)
            with contextlib.closing(_client(graph)) as client:
                for number in range(40):
                    update = f'INSERT DATA {{ <http://ex/s> <http://ex/p> "{number}" }}'
                    try:
                        client.apply_mutation("sparql_http_update_v1", update)
                        written += 1
                    except EngineResponseError as error:
                        refused.append(str(error))
    print("written", written, "refused", len(refused))
    assert refused == []
    assert written > 40
