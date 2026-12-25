"""Tag-based masking policies over the served wire (MEDULLA-FEDERATED-QUERY-R706).

Policies are `QueryPolicy` records the loader reads from the queried graph's own
snapshot, bound to columns through promoted classification claims (R706.7); a
graph's policy never applies to another graph's read. A deployment holds the one
`MEDULLA_TENANT` tenant (MEDULLA-IDENTITY-R727): a foreign-tenant context is
refused `AUTH_TENANT_MISMATCH` at the door, before any handler runs. The served
isolation proofs therefore carry one verified tenant over two graphs, plus the
door refusal for a foreign context.
"""

from __future__ import annotations

import os
import uuid

import pytest
from conftest import request_context, tenant_request_context

from medulla.client import MedullaClient

FOREIGN_TENANT = "tenant:policy-other"


async def _connect(graph: str, *, foreign: bool = False) -> MedullaClient:
    context = tenant_request_context(FOREIGN_TENANT) if foreign else request_context()
    return await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        graph_name=graph,
        verified_context=context,
    )


async def _create_graphs(*names: str) -> None:
    creator = await _connect(names[0])
    try:
        for name in names:
            await creator.tenants.create(name)
    finally:
        await creator.close()


async def _people(client: MedullaClient, label: str, count: int) -> None:
    for index in range(count):
        await client.nodes.add(
            f"{label}-{index}-{uuid.uuid4().hex}",
            {
                "type": label,
                "email": f"person{index}@example.invalid",
                "region": "eu",
            },
        )


async def _ids(client: MedullaClient, label: str) -> list[str]:
    result = await client.query.uql(f"MATCH (:{label})")
    return sorted(row["id"] for row in result["rows"])


# proves R706.7: Policy load
# spec: MEDULLA-FEDERATED-QUERY-R706.7
@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R706.7")
@pytest.mark.asyncio
async def test_cross_tenant_policy_not_applied() -> None:
    """A policy written in one graph binds only that graph's reads: the other
    graph reads the same rows it read before the policy existed, and a malformed
    policy in the first graph refuses that graph's reads with
    POLICY_RECORD_INVALID while the other graph still runs. A foreign-tenant
    context never reaches either read: the door refuses it."""
    label = f"PolicyPerson{uuid.uuid4().hex[:8]}"
    tag = f"pii.email.{uuid.uuid4().hex[:8]}"
    graph_a = f"pol-a-{uuid.uuid4().hex[:8]}"
    graph_b = f"pol-b-{uuid.uuid4().hex[:8]}"
    await _create_graphs(graph_a, graph_b)
    tenant_a = await _connect(graph_a)
    tenant_b = await _connect(graph_b)
    try:
        await _people(tenant_a, label, 2)
        await _people(tenant_b, label, 2)
        before_b = await _ids(tenant_b, label)
        assert len(before_b) == 2

        # Graph A: a promoted claim binds the column to the tag, and an
        # operator-written policy masks the tag.
        await tenant_a.nodes.add(
            f"claim-{uuid.uuid4().hex}",
            {
                "type": "ClassificationClaim",
                "asset": f"col:{label}.email",
                "state": "promoted",
                "categories": [tag],
            },
        )
        # A policy written before its marking is registered refuses (R706.4);
        # registering the `marking:<tag>` node lets the same policy serve.
        await tenant_a.nodes.add(
            f"policy-{uuid.uuid4().hex}",
            {
                "type": "QueryPolicy",
                "kind": "mask",
                "tag": tag,
                "method": "redact",
                "principals_exempt": [],
            },
        )
        with pytest.raises(Exception) as unregistered:
            await _ids(tenant_a, label)
        assert "POLICY_TAG_UNKNOWN" in str(unregistered.value)
        assert tag not in str(unregistered.value)
        await tenant_a.nodes.add(f"marking:{tag}", {"type": "Marking"})
        assert len(await _ids(tenant_a, label)) == 2, "a valid policy still serves"
        assert await _ids(tenant_b, label) == before_b, "the other graph reads raw"

        # A malformed policy in graph A refuses A's reads; graph B is untouched. The
        # answer tells the code; the record it comes from is told to the log only.
        bad = f"policy-bad-{uuid.uuid4().hex}"
        await tenant_a.nodes.add(
            f"{bad}-1",
            {
                "type": "QueryPolicy",
                "kind": "mask",
                "tag": tag,
                "method": "scramble",
            },
        )
        with pytest.raises(Exception) as refused:
            await _ids(tenant_a, label)
        assert "POLICY_RECORD_INVALID" in str(refused.value)
        assert bad not in str(refused.value) and tag not in str(refused.value)
        assert await _ids(tenant_b, label) == before_b

        # The door: a foreign-tenant context is refused before any read, for
        # every graph alike (MEDULLA-IDENTITY-R727).
        foreign = await _connect(graph_a, foreign=True)
        try:
            with pytest.raises(Exception) as refused_foreign:
                await _ids(foreign, label)
            assert "AUTH_TENANT_MISMATCH" in str(refused_foreign.value)
        finally:
            await foreign.close()
    finally:
        await tenant_a.close()
        await tenant_b.close()


# proves R706.5: Evidence
# spec: MEDULLA-FEDERATED-QUERY-R706.5
@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R706.5")
@pytest.mark.asyncio
async def test_explain_lists_policies() -> None:
    """EXPLAIN lists each policy the plan is rewritten under with its tag, kind and
    column, and the record carries no masked value; a graph with no policy lists
    none, and a foreign-tenant context is refused at the door."""
    label = f"PolicyExplain{uuid.uuid4().hex[:8]}"
    tag = f"region.{uuid.uuid4().hex[:8]}"
    graph_a = f"polx-a-{uuid.uuid4().hex[:8]}"
    graph_b = f"polx-b-{uuid.uuid4().hex[:8]}"
    await _create_graphs(graph_a, graph_b)
    tenant_a = await _connect(graph_a)
    tenant_b = await _connect(graph_b)
    try:
        await _people(tenant_a, label, 1)
        await _people(tenant_b, label, 1)
        await tenant_a.nodes.add(f"marking:{tag}", {"type": "Marking"})
        await tenant_a.nodes.add(
            f"policy-{uuid.uuid4().hex}",
            {
                "type": "QueryPolicy",
                "kind": "row_filter",
                "tag": tag,
                "predicate": "region = 'eu'",
            },
        )
        explained = await tenant_a.query.uql(f"EXPLAIN MATCH (:{label})")
        assert explained["kind"] == "explain"
        assert explained["applied_policies"] == [
            {"tag": tag, "kind": "row_filter", "column": ""}
        ]
        assert "region" not in str({**explained, "applied_policies": []})
        other = await tenant_b.query.uql(f"EXPLAIN MATCH (:{label})")
        assert other.get("applied_policies", []) == []
        foreign = await _connect(graph_a, foreign=True)
        try:
            with pytest.raises(Exception) as refused:
                await foreign.query.uql(f"EXPLAIN MATCH (:{label})")
            assert "AUTH_TENANT_MISMATCH" in str(refused.value)
        finally:
            await foreign.close()
    finally:
        await tenant_a.close()
        await tenant_b.close()


# spec: MEDULLA-FEDERATED-QUERY-R706.4
@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R706.4")
@pytest.mark.asyncio
async def test_mask_refusals() -> None:
    """A policy written before its `marking:<tag>` node refuses every read of its
    graph with POLICY_TAG_UNKNOWN and runs nothing unmasked; registering the
    marking lets the same policy serve; another graph never sees the refusal."""
    label = f"PolicyRefusal{uuid.uuid4().hex[:8]}"
    tag = f"pii.{uuid.uuid4().hex[:8]}"
    graph_a = f"polr-a-{uuid.uuid4().hex[:8]}"
    graph_b = f"polr-b-{uuid.uuid4().hex[:8]}"
    await _create_graphs(graph_a, graph_b)
    tenant_a = await _connect(graph_a)
    tenant_b = await _connect(graph_b)
    try:
        await _people(tenant_a, label, 2)
        await _people(tenant_b, label, 1)
        await tenant_a.nodes.add(
            f"policy-{uuid.uuid4().hex}",
            {
                "type": "QueryPolicy",
                "kind": "mask",
                "tag": tag,
                "method": "redact",
                "principals_exempt": [],
            },
        )
        with pytest.raises(Exception) as refused:
            await _ids(tenant_a, label)
        assert "POLICY_TAG_UNKNOWN" in str(refused.value)
        assert len(await _ids(tenant_b, label)) == 1

        await tenant_a.nodes.add(f"marking:{tag}", {"type": "Marking"})
        assert len(await _ids(tenant_a, label)) == 2
    finally:
        await tenant_a.close()
        await tenant_b.close()


# spec: MEDULLA-FEDERATED-QUERY-R706.4
@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R706.4")
def test_masked_column_over_sql_returns_masked_value(clean_graph) -> None:
    """A raw-value request of a tagged column over the served SQL read is not refused:
    it receives the masked value (`[REDACTED]` for `redact`), and an untagged column of
    the same row stays raw."""
    table = f"masked_{uuid.uuid4().hex[:10]}"
    tag = f"pii.{uuid.uuid4().hex[:8]}"
    clean_graph.query.sql(
        f"CREATE TABLE {table} (id BIGINT PRIMARY KEY, email TEXT, city TEXT)"
    )
    clean_graph.query.sql(
        f"INSERT INTO {table} VALUES (1, 'person1@example.invalid', 'oslo')"
    )
    clean_graph.nodes.add(f"marking:{tag}", {"type": "Marking"})
    clean_graph.nodes.add(
        f"policy-{uuid.uuid4().hex}",
        {
            "type": "QueryPolicy",
            "kind": "mask",
            "tag": tag,
            "method": "redact",
            "principals_exempt": [],
        },
    )
    clean_graph.nodes.add(
        f"claim-{uuid.uuid4().hex}",
        {
            "type": "ClassificationClaim",
            "asset": f"col:{table}.email",
            "state": "promoted",
            "categories": [tag],
        },
    )
    rows = clean_graph.query.sql(f"SELECT email, city FROM {table}")
    assert rows == [{"email": "[REDACTED]", "city": "oslo"}]
