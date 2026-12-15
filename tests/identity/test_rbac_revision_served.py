"""Served proof for MEDULLA-DECISION-ENGINE-R036.103: one RBAC revision path.

Every write that moves the durable authority revision runs under the lock the RBAC
layer holds, so two RBAC writes racing on separate connections both commit and
neither is refused as stale. A refusal that does occur carries its declared code,
never an unclassified INTERNAL.
"""

import os
import threading
import uuid

import pytest
from conftest import request_context

from medulla.client import EngineResponseError, SyncMedullaClient


@pytest.mark.spec("MEDULLA-DECISION-ENGINE-R036.103")
def test_racing_rbac_writes_both_commit_without_a_stale_revision():
    suffix = uuid.uuid4().hex[:8]
    writers = 6
    start = threading.Barrier(writers)
    outcomes: list[object] = [None] * writers

    def write(index: int) -> None:
        client = SyncMedullaClient.connect(
            socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
            verified_context=request_context(),
        )
        try:
            start.wait(timeout=30)
            outcomes[index] = client.rbac.add_role(f"race-{suffix}-{index}")
        except EngineResponseError as error:
            outcomes[index] = error
        finally:
            client.close()

    threads = [threading.Thread(target=write, args=(i,)) for i in range(writers)]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join(timeout=60)

    refusals = [o for o in outcomes if isinstance(o, EngineResponseError)]
    assert not [r for r in refusals if "INTERNAL" in str(r)], refusals
    assert not refusals, f"a racing RBAC write was refused: {refusals}"
    assert outcomes == ["role_added"] * writers
