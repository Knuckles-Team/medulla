"""What the engine stores, it reads again (MEDULLA-DURABLE-KERNEL-R895).

A served engine writes one row with a large answer and one with a large request. The
process ends with SIGKILL, so the next start reads every record.
"""

from __future__ import annotations

import time

import pytest
from conftest import find_server_binary, request_context
from test_canonical_body_served import _claim_request, _submit_request
from test_upgrade_store_listing import AGENT, AUTH_SECRET, SIGNER_KEY, _Store

from medulla.client import MedullaClient

pytestmark = [
    pytest.mark.no_engine,  # Each case owns its engine on its own store.
    pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R895"),
]

GRAPH = "large-rows"
CHAIN = 250


async def _client(store: _Store, graph: str, **context) -> MedullaClient:
    return await MedullaClient.connect(
        socket_path=store.socket,
        auth_secret=AUTH_SECRET,
        graph_name=graph,
        verified_context=request_context(**context),
    )


def _answers_after_a_hard_stop(tmp_path, write, read) -> None:
    binary = find_server_binary()
    if binary is None:
        pytest.skip("build the full-featured engine binary before this served test")
    store = _Store(tmp_path)

    async def written() -> None:
        first = await _client(
            store, "__commons__", roles=[], scopes=["security:bootstrap"]
        )
        await first.consensus.bootstrap_system_identity(
            agent_id=AGENT, signer_id=AGENT, signer_key=SIGNER_KEY
        )
        await first.close()
        commons = await _client(store, "__commons__")
        await commons.tenants.create(GRAPH)
        await commons.close()
        client = await _client(store, GRAPH)
        await write(client)
        await client.close()

    async def answered() -> None:
        client = await _client(store, GRAPH)
        await read(client)
        await client.close()

    store.run(binary, written, hard=True)
    store.run(binary, answered)


def test_a_write_with_a_large_answer_survives_a_hard_stop(tmp_path) -> None:
    names = [f"node-{number:05}" for number in range(CHAIN)]

    async def write(client: MedullaClient) -> None:
        nodes = [
            {"op": "add_node", "id": n, "properties": {"type": "T"}} for n in names
        ]
        edges = [
            {
                "op": "add_edge",
                "source": source,
                "target": target,
                "properties": {"relationship": "ancestor"},
            }
            for source, target in zip(names, names[1:], strict=False)
        ]
        await client.lifecycle.batch_update(nodes + edges)
        answer = await client.reasoning.reason(transitive_properties=["ancestor"])
        assert answer["inferred_count"] > 30_000

    async def read(client: MedullaClient) -> None:
        assert await client.nodes.properties(names[-1])

    _answers_after_a_hard_stop(tmp_path, write, read)


def test_a_write_with_large_metadata_survives_a_hard_stop(tmp_path) -> None:
    now_ms = int(time.time() * 1000)
    item, text = "workitem:large", "m" * 2_000_000

    async def write(client: MedullaClient) -> None:
        tenant = request_context()["tenant"]
        request = _submit_request(item, now_ms)
        request["context"]["graph"] = GRAPH
        await client.work_items.submit(request)
        claim = await client.work_items.claim(
            _claim_request(item, now_ms + 1), idempotency_key="claim-large"
        )
        assert claim["claimed"] is True, claim
        changed = await client.work_items.cas_metadata(
            tenant=tenant,
            work_item_id=item,
            expected_status=["leased", "running"],
            now_ms=now_ms + 2,
            expected_lease={
                "worker_ref": AGENT,
                "lease_epoch": claim["lease_epoch"],
                "fencing_token": claim["fencing_token"],
            },
            expected_metadata={"a": 2},
            set_metadata={"text": text},
            idempotency_key="cas-large",
        )
        assert changed["outcome"] == "applied", changed

    async def read(client: MedullaClient) -> None:
        tenant = request_context()["tenant"]
        kept = await client.work_items.get(tenant=tenant, work_item_id=item)
        assert kept is not None and kept["metadata"] == {"text": text}

    _answers_after_a_hard_stop(tmp_path, write, read)
