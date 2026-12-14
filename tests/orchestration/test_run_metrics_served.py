"""MEDULLA-ORCH-VOCAB-R820.1: the served ``RunMetrics`` read.

Cost and tokens are per solved run, a group with no solved run is left out, a
population that solved nothing abstains instead of answering zero, and a tenant
other than the verified one is refused.
"""

from __future__ import annotations

import asyncio
import os
import uuid
from typing import Any

import msgpack
import pytest
from conftest import TEST_TENANT, request_context

from medulla.client import MedullaClient

# (agent, termination, completed_at_ms, cost_usd, output_tokens)
_RUNS = [
    ("a", "final_answer", 10, 1.0, 100),
    ("a", "final_answer", 20, 3.0, 300),
    ("a", "error", 30, 5.0, 500),
    ("b", "final_answer", 40, None, 50),
    ("c", "stuck", 50, 9.0, 900),
]


def _body(payload: Any) -> Any:
    if isinstance(payload, (bytes, bytearray)):
        return msgpack.unpackb(payload, raw=False)
    return payload


async def _metrics(client: MedullaClient, graph: str, request: dict) -> dict:
    return _body(await client._send("RunMetrics", {"request": request}, graph))


async def _scenario(graph: str) -> None:
    client = await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(),
        timeout=30,
    )
    try:
        await client.tenants.create(graph, "Global")
        from medulla.generated import graph as generated_graph

        for index, (agent, termination, at, run_cost, run_tokens) in enumerate(_RUNS):
            props: dict[str, Any] = {
                "node_type": "RunTrace",
                "run_trace_id": f"trace-{index}",
                "runTaskClass": "fix",
                "agentId": agent,
                "projectId": "p",
                "terminationReason": termination,
                "completedAtMs": at,
                "outputTokens": run_tokens,
            }
            if run_cost is not None:
                props["costUsd"] = run_cost
            await generated_graph.send_add_node(
                client,
                {
                    "node_id": f"run:{index}",
                    "properties_msgpack": msgpack.packb(props),
                },
                graph,
            )

        base = {"tenant": TEST_TENANT, "group_by": "agent"}
        # Agent a solved two runs at 1.0 and 3.0 and its failed run is not charged
        # to a solve; b reports no cost and c solved nothing, so both are left out.
        cost = await _metrics(client, graph, {**base, "query": "cost"})
        # The answer is `{query, groups, abstained?}`: `abstained` is optional and
        # the engine omits it while the population can answer, so a non-abstaining
        # read carries no such key rather than a null one.
        assert cost.get("abstained") is None
        assert cost["groups"] == [{"key": "a", "value": 2.0, "trace_count": 3}]
        tokens = await _metrics(client, graph, {**base, "query": "tokens"})
        assert {g["key"]: g["value"] for g in tokens["groups"]} == {
            "a": 200.0,
            "b": 50.0,
        }
        solved = await _metrics(client, graph, {**base, "query": "solved"})
        assert {g["key"]: g["value"] for g in solved["groups"]} == {"a": 2.0, "b": 1.0}

        # A completion window keeps the runs completed inside [start_ms, end_ms).
        windowed = await _metrics(
            client,
            graph,
            {**base, "query": "cost", "window": {"start_ms": 0, "end_ms": 15}},
        )
        assert windowed["groups"] == [{"key": "a", "value": 1.0, "trace_count": 1}]

        # No solved run in the population: abstain, never a zero.
        none = await _metrics(
            client,
            graph,
            {**base, "query": "cost", "window": {"start_ms": 25, "end_ms": 35}},
        )
        assert none["groups"] == []
        assert none["abstained"] == "NO_SOLVED_RUNS"

        # A tenant other than the verified one, and an empty window, are refused.
        with pytest.raises(Exception, match="ACCESS_DENIED"):
            await _metrics(client, graph, {"tenant": "other-tenant", "query": "cost"})
        with pytest.raises(Exception, match="INVALID_ARGUMENT"):
            await _metrics(
                client,
                graph,
                {**base, "query": "cost", "window": {"start_ms": 9, "end_ms": 9}},
            )
        await client.tenants.delete(graph)
    finally:
        await client.close()


# spec: MEDULLA-ORCH-VOCAB-R820.1
@pytest.mark.spec("MEDULLA-ORCH-VOCAB-R820.1")
def test_run_metrics_groups_solved_runs_and_refuses_a_foreign_tenant():
    asyncio.run(_scenario(f"run-metrics-{uuid.uuid4().hex[:8]}"))


async def _technique_scenario(graph: str) -> None:
    client = await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(),
        timeout=30,
    )
    try:
        await client.tenants.create(graph, "Global")
        from medulla.generated import graph as generated_graph

        # (technique, arm, config, latency_ms, score)
        runs = [
            ("rerank", "a", "sha256:1", 100, 0.5),
            ("rerank", "a", "sha256:1", 300, 0.9),
            ("rerank", "b", "sha256:1", 900, 0.1),
            ("rerank", "a", "sha256:2", 900, 0.1),
            ("other", "a", "sha256:1", 900, 0.1),
        ]
        for index, (technique, arm, config, latency, score) in enumerate(runs):
            props: dict[str, Any] = {
                "node_type": "RunTrace",
                "run_trace_id": f"technique-trace-{index}",
                "terminationReason": "final_answer",
                "completedAtMs": 10 + index,
                "techniqueId": technique,
                "armId": arm,
                "configDigest": config,
                "latencyMs": latency,
                "benchmarkScore": score,
                "costUsd": 0.5,
            }
            await generated_graph.send_add_node(
                client,
                {
                    "node_id": f"technique-run:{index}",
                    "properties_msgpack": msgpack.packb(props),
                },
                graph,
            )
        measure = {
            "tenant": TEST_TENANT,
            "technique": "rerank",
            "arm": "a",
            "config_digest": "sha256:1",
        }
        mean_latency = await _metrics(client, graph, {**measure, "query": "latency"})
        assert mean_latency["groups"] == [
            {"key": "all", "value": 200.0, "trace_count": 2}
        ]
        mean_score = await _metrics(client, graph, {**measure, "query": "score"})
        assert abs(mean_score["groups"][0]["value"] - 0.7) < 1e-9
        cost = await _metrics(client, graph, {**measure, "query": "cost"})
        assert cost["groups"][0]["value"] == 0.5
        # A measure nothing matches abstains instead of answering zero.
        nothing = await _metrics(
            client, graph, {**measure, "arm": "zzz", "query": "latency"}
        )
        assert nothing["groups"] == []
        assert nothing["abstained"] == "NO_SOLVED_RUNS"
        with pytest.raises(Exception, match="INVALID_ARGUMENT"):
            await _metrics(client, graph, {**measure, "technique": "", "query": "cost"})
        await client.tenants.delete(graph)
    finally:
        await client.close()


# spec: MEDULLA-ORCH-VOCAB-R820.1.1
@pytest.mark.spec("MEDULLA-ORCH-VOCAB-R820.1.1")
def test_run_metrics_filters_one_technique_arm_and_config():
    asyncio.run(_technique_scenario(f"run-technique-{uuid.uuid4().hex[:8]}"))


async def _evidence_scenario(graph: str) -> None:
    client = await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(),
        timeout=30,
    )
    try:
        await client.tenants.create(graph, "Global")
        from medulla.generated import graph as generated_graph

        for index, (agent, termination, at, run_cost, run_tokens) in enumerate(_RUNS):
            props: dict[str, Any] = {
                "node_type": "RunTrace",
                "run_trace_id": f"evidence-trace-{index}",
                "agentId": agent,
                "projectId": "p",
                "terminationReason": termination,
                "completedAtMs": at,
                "outputTokens": run_tokens,
            }
            if run_cost is not None:
                props["costUsd"] = run_cost
            await generated_graph.send_add_node(
                client,
                {
                    "node_id": f"evidence-run:{index}",
                    "properties_msgpack": msgpack.packb(props),
                },
                graph,
            )
        base = {"tenant": TEST_TENANT, "group_by": "agent", "query": "tokens"}
        first = await _metrics(client, graph, {**base, "limit": 1})
        assert first["accounting_version"] >= 1
        assert first["observation_interval"] == {"start_ms": 10, "end_ms": 50}
        assert first["index_watermark_ms"] == 50
        assert first["source_coverage"] == {"expected_runs": 5, "recorded_runs": 5}
        assert [g["key"] for g in first["groups"]] == ["a"]
        cursor = first["next_cursor"]
        assert cursor
        second = await _metrics(client, graph, {**base, "limit": 1, "cursor": cursor})
        assert [g["key"] for g in second["groups"]] == ["b"]
        assert second.get("next_cursor") is None

        windowed = await _metrics(
            client, graph, {**base, "window": {"start_ms": 15, "end_ms": 45}}
        )
        assert windowed["observation_interval"] == {"start_ms": 15, "end_ms": 45}
        assert windowed["source_coverage"] == {"expected_runs": 5, "recorded_runs": 3}

        with pytest.raises(Exception, match="CURSOR_INVALID"):
            await _metrics(client, graph, {**base, "cursor": "not-a-cursor"})
        with pytest.raises(Exception, match="INVALID_ARGUMENT"):
            await _metrics(client, graph, {**base, "limit": 501})
        await client.tenants.delete(graph)
    finally:
        await client.close()


# spec: MEDULLA-ORCH-VOCAB-R820.2
@pytest.mark.spec("MEDULLA-ORCH-VOCAB-R820.2")
def test_answer_carries_accounting_version_interval_coverage_and_pages():
    asyncio.run(_evidence_scenario(f"run-evidence-{uuid.uuid4().hex[:8]}"))


def _usage_engine(tmp_path_factory, knobs: list[str]):
    """Start one engine with the given ``--knob`` values; yield socket and secret."""
    import secrets

    from conftest import (
        TEST_AGENT_ID,
        TEST_SIGNER_KEY,
        bootstrap_context,
        find_server_binary,
        server_timeout,
        spawn_server,
        stop_server,
        strict_server_env,
        wait_for_server,
    )

    from medulla.client import SyncMedullaClient

    binary = find_server_binary()
    assert binary, (
        "supply a prebuilt full MEDULLA_TEST_BINARY; no cold build is attempted"
    )
    runtime = tmp_path_factory.mktemp("usage-limits")
    socket_path = str(runtime / "engine.sock")
    persist = runtime / "persist"
    persist.mkdir()
    log_path = runtime / "engine.log"
    secret = secrets.token_hex(32)
    env = strict_server_env(
        str(runtime / "security"), auth_secret=secret, persist_dir=str(persist)
    )
    args = [binary, "--socket-path", socket_path]
    for knob in knobs:
        args += ["--knob", knob]
    process = spawn_server(args, env=env, log_path=log_path)
    try:
        wait_for_server(process, socket_path, name="usage engine", log_path=log_path)
        with SyncMedullaClient.connect(
            socket_path=socket_path,
            auth_secret=secret,
            verified_context=bootstrap_context(),
            timeout=server_timeout(),
        ) as bootstrap:
            bootstrap.consensus.bootstrap_system_identity(
                agent_id=TEST_AGENT_ID,
                signer_id=TEST_AGENT_ID,
                signer_key=TEST_SIGNER_KEY,
            )
        yield socket_path, secret
    finally:
        stop_server(process, name="usage engine", log_path=log_path)


@pytest.fixture(scope="module")
def configured_usage_engine(tmp_path_factory):
    yield from _usage_engine(
        tmp_path_factory,
        [
            "usage.query_p95_ms=250.5",
            "usage.dataset_rows=100000",
            "usage.workload=run-trace-metrics",
            "usage.measurement_boundary=handler entry to response",
        ],
    )


@pytest.fixture(scope="module")
def unconfigured_usage_engine(tmp_path_factory):
    yield from _usage_engine(tmp_path_factory, [])


async def _usage_limits(socket_path: str, secret: str) -> dict:
    client = await MedullaClient.connect(
        socket_path=socket_path,
        auth_secret=secret,
        verified_context=request_context(),
        timeout=30,
    )
    try:
        return _body(await client._send("UsageLiveLimits", None, None))
    finally:
        await client.close()


# spec: MEDULLA-ORCH-VOCAB-R820.3
@pytest.mark.spec("MEDULLA-ORCH-VOCAB-R820.3")
def test_usage_limits_publish_knob_values_or_refuse_unset(
    configured_usage_engine, unconfigured_usage_engine
):
    socket_path, secret = configured_usage_engine
    limits = asyncio.run(_usage_limits(socket_path, secret))
    assert limits["query_p95_ms"] == 250.5
    assert limits["dataset_rows"] == 100_000
    assert limits["workload"] == "run-trace-metrics"
    assert limits["measurement_boundary"] == "handler entry to response"
    assert limits["unit"] == "ms"
    assert limits["profile_revision"] >= 1
    assert limits["contract_revision"]

    # An engine whose usage knobs are unset publishes nothing and defaults nothing.
    socket_path, secret = unconfigured_usage_engine
    with pytest.raises(Exception, match="USAGE_LIMITS_UNSET"):
        asyncio.run(_usage_limits(socket_path, secret))
