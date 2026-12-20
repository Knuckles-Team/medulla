"""MEDULLA-DECISION-ENGINE-R651.7 served episodic-to-semantic promotion: a
group of episodes reaches the support threshold, the gated `Consolidate` route
takes the current admit receipt, and the semantic node reads back with one
`CONSOLIDATES` edge per episode.

The admission gate (R141.104) intercepts `Consolidate` before the graph route:
a group below `knob memory.promote_min_support` carries its own admitted
receipt and is then refused by the support check; a group at the threshold
without a receipt is refused by the gate first.
"""

from __future__ import annotations

import hashlib
import json
from typing import Any

import msgpack
import pytest
from _memory_receipts import benchmark, pin_policy, submit

from medulla import decision_client as dc
from medulla.client import EngineResponseError

SEMANTIC_ID = "semantic:build"
EPISODES = ["episode:1", "episode:2", "episode:3"]


def _body(payload: Any) -> Any:
    if isinstance(payload, (bytes, bytearray)):
        return msgpack.unpackb(payload, raw=False)
    return payload


def _props() -> dict[str, Any]:
    return {"id": SEMANTIC_ID, "pattern_key": "build", "support_count": 3}


def _candidate_digest(episodes: list[str], props: dict[str, Any]) -> str:
    """The digest the router binds a promotion candidate to: the compact,
    key-sorted JSON of the sorted cluster and the semantic props."""
    canonical = {"episodic_ids": sorted(set(episodes)), "semantic_props": props}
    text = json.dumps(
        canonical, sort_keys=True, separators=(",", ":"), ensure_ascii=False
    )
    return hashlib.sha256(text.encode()).hexdigest()


def _consolidate(
    client: Any, episodes: list[str], props: dict[str, Any], receipts: list[str]
) -> Any:
    return client._send(
        "Consolidate",
        {
            "episodic_ids": episodes,
            "semantic_props_msgpack": msgpack.packb(props),
            "admit_receipt_digests": receipts,
        },
    )


def _admit_receipt(
    client: Any, policy_ref: dict[str, Any], key: str, episodes: list[str]
) -> str:
    """An admitted benchmark receipt bound to the promotion candidate of
    ``episodes``: the semantic node, the cluster digest and the head revision
    of the semantic node, which is 0 while the node is absent."""
    request = benchmark(
        policy_ref,
        key,
        True,
        record_id=SEMANTIC_ID,
        change_kind="consolidate",
        baseline={"revision": 0, "digest": "0" * 64},
        candidate={"revision": 1, "digest": _candidate_digest(episodes, _props())},
    )
    receipt = submit(client, dc.memory_benchmark_op(request))["state"]["output"][
        "receipt"
    ]
    assert receipt["verdict"] == "admit", receipt
    return receipt["receipt_digest"]


# spec: MEDULLA-DECISION-ENGINE-R651.7
def test_episodes_promote_to_semantic_fact(clean_graph):
    client = clean_graph
    policy_ref, _ = pin_policy(client)
    for episode in EPISODES:
        client._send(
            "AddNode",
            {
                "node_id": episode,
                "properties_msgpack": msgpack.packb({"type": "EpisodicMemory"}),
            },
        )

    # The admission gate (R141.104) intercepts Consolidate before the graph
    # route, so the support check (R651.7) runs after it: a below-threshold
    # group carries its own admitted receipt and is then refused with the
    # registered code.
    two_digest = _admit_receipt(client, policy_ref, "consolidate-2", EPISODES[:2])
    with pytest.raises(EngineResponseError, match="MEMORY_SUPPORT_BELOW_THRESHOLD"):
        _consolidate(client, EPISODES[:2], _props(), [two_digest])

    # Every call without a current receipt is refused by the gate first, the
    # three-episode one included.
    with pytest.raises(EngineResponseError, match="MEMORY_RECEIPT_REQUIRED"):
        _consolidate(client, EPISODES, _props(), [])

    three_digest = _admit_receipt(client, policy_ref, "consolidate-1", EPISODES)
    semantic = _consolidate(client, EPISODES, _props(), [three_digest])
    assert semantic == SEMANTIC_ID

    node = _body(client._send("GetNodeProperties", {"node_id": semantic}))
    assert node["type"] == "SemanticMemory"
    assert node["pattern_key"] == "build"
    assert node["support_count"] == 3
    assert node["consolidated_from_count"] == 3
    assert f"memory:receipt={three_digest}" in node["premises"]
    for episode in EPISODES:
        edges = _body(
            client._send(
                "GetEdgeProperties", {"source_id": semantic, "target_id": episode}
            )
        )
        # The read answers every edge between the pair, one property map each.
        assert [edge["relationship"] for edge in edges] == ["CONSOLIDATES"], edges


# spec: MEDULLA-DECISION-ENGINE-R651.8
def test_reinforce_and_decay_share_importance(clean_graph):
    """Reinforce adds its weight up to the importance cap and decay halves the
    importance every half-life; both change the one ``importance`` property."""
    client = clean_graph
    node = "memory:importance-1"
    client._send(
        "AddNode",
        {
            "node_id": node,
            "properties_msgpack": msgpack.packb(
                {
                    "type": "EpisodicMemory",
                    "importance": 1.0,
                    "access_count": 0,
                    "last_access_ms": 0,
                    "last_decay_ms": 0,
                }
            ),
        },
    )

    def importance() -> float:
        props = _body(client._send("GetNodeProperties", {"node_id": node}))
        return float(props["importance"])

    assert client._send("Reinforce", {"node_id": node, "now_ms": 500, "weight": 2.0})
    assert importance() == 3.0
    # 2000 ms since `last_decay_ms` over a 1000 ms half-life: two halvings.
    assert (
        client._send(
            "DecayMemories",
            {"now_ms": 2_000, "half_life_ms": 1_000, "ids": [node]},
        )
        == 1
    )
    assert importance() == 0.75
    # Reinforcement stops at the default cap of 10.0.
    assert client._send(
        "Reinforce", {"node_id": node, "now_ms": 3_000, "weight": 100.0}
    )
    assert importance() == 10.0
