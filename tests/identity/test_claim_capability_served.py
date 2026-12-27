"""The verification of a claim capability answers, and tells a stranger nothing.

It is a read that is answered in the turn of the writer of the graph
(MEDULLA-IDENTITY-R760.29), so it is asked for here by everybody who may ask.
"""

from __future__ import annotations

import asyncio
import time
import uuid
from collections.abc import Callable

import pytest
from conftest import tenant_request_context
from test_canonical_body_served import _claim_request, _submit_request

from medulla.client import SyncMedullaClient
from medulla.generated import coordination

from .test_governance_record_paths_served import AGENT, Scene, _refusal, scene

pytestmark = pytest.mark.spec("MEDULLA-IDENTITY-R760.29")

__all__ = ["scene"]
NOT_VERIFIED = "ACCESS_DENIED: WorkItem claim capability not verified"


def _minted(scene: Scene, lease_ms: int = 60_000) -> tuple[str, bytes]:
    """A work item that the agent of the scene holds, and the capability of its lease."""
    item, now = f"work-item:{uuid.uuid4().hex}", int(time.time() * 1000)
    request = _submit_request(item, now)
    request["context"]["graph"] = scene.graph
    request["max_tenant_in_flight"] = 1_000
    scene.system.work_items.submit(request)
    claim = {
        **_claim_request(item, now + 1),
        "worker_ref": AGENT,
        "max_tenant_in_flight": 1_000,
        "lease_ms": lease_ms,
    }
    claimed = scene.agent.work_items.claim(claim, idempotency_key=f"claim-{item}")
    assert claimed["claimed"] is True, claimed
    named = {"schema_version": "1", "work_item_id": item}
    minted = _asked(
        scene.agent, coordination.send_mint_work_item_claim_capability, named
    )
    assert (minted["decision"], minted["valid"]) == ("minted", True), minted
    return item, bytes(minted["capability"])


def _asked(client: SyncMedullaClient, send: Callable, named: dict) -> dict:
    """The answer to a request of the session of its work item.

    A capability belongs to the session that minted it, and the engine knows a session by the
    idempotency key of its requests.
    """
    key = f"session-{named['work_item_id']}"
    call = send(client._client, {"request": named}, idempotency_key=key)
    return asyncio.run_coroutine_threadsafe(call, client._loop).result(30).payload


def _verify(client: SyncMedullaClient, item: str, capability: bytes) -> dict:
    named = {"schema_version": "1", "work_item_id": item, "capability": capability}
    send = coordination.send_verify_work_item_claim_capability
    return _asked(client, send, named)


def test_the_holder_of_a_lease_is_verified_as_often_as_it_asks(scene: Scene) -> None:
    item, capability = _minted(scene)
    for _ in range(3):
        assert _verify(scene.agent, item, capability)["valid"] is True


def _changed(capability: bytes) -> bytes:
    return capability[:-1] + bytes([capability[-1] ^ 1])


@pytest.mark.parametrize(
    "change",
    [_changed, lambda _: b"", lambda whole: whole[:8]],
    ids=["one-bit-changed", "empty", "cut-short"],
)
def test_another_capability_is_not_verified(
    scene: Scene, change: Callable[[bytes], bytes]
) -> None:
    item, capability = _minted(scene)
    refused = _refusal(lambda: _verify(scene.agent, item, change(capability)))
    assert NOT_VERIFIED in refused
    # One of another work item is as wrong, and a wrong question spoils nothing.
    other, theirs = _minted(scene)
    assert NOT_VERIFIED in _refusal(lambda: _verify(scene.agent, item, theirs))
    assert _verify(scene.agent, item, capability)["valid"] is True
    assert _verify(scene.agent, other, theirs)["valid"] is True


def test_the_capability_ends_with_its_lease(scene: Scene) -> None:
    item, capability = _minted(scene, lease_ms=2_000)
    assert _verify(scene.agent, item, capability)["valid"] is True
    time.sleep(2.2)
    assert NOT_VERIFIED in _refusal(lambda: _verify(scene.agent, item, capability))


def test_nobody_else_is_told_that_it_is_good(scene: Scene) -> None:
    item, capability = _minted(scene)
    assert NOT_VERIFIED in _refusal(lambda: _verify(scene.system, item, capability))
    stranger = SyncMedullaClient.connect(
        graph_name=scene.graph,
        verified_context=tenant_request_context("tenant-elsewhere", agent_id=AGENT),
    )
    try:
        refused = _refusal(lambda: _verify(stranger, item, capability))
        assert "INTERNAL" not in refused, refused
        absent = _refusal(lambda: _verify(stranger, "work-item:absent", capability))
        assert refused == absent
    finally:
        stranger.close()
