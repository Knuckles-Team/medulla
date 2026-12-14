"""The one expansion port, served (MEDULLA-FEDERATED-QUERY-R651.3, R651.4, R651.7).

An engine whose `nl_query` section points at a scripted chat endpoint serves `Discover`
mode `deep` and the retrieval round's feedback operator through the one
`ExpansionProvider`. The stub counts every chat call.
"""

from __future__ import annotations

import uuid
from typing import Any

import msgpack
import pytest
from expansion_harness import ChatStub, connect, served_engine

from medulla.client import EngineResponseError

ANSWER = ["a passage about replica recovery", "replica recovery steps", "wal replay"]


def _decode(value: Any) -> Any:
    if isinstance(value, (bytes, bytearray)):
        return msgpack.unpackb(value, raw=False)
    return value


def _doc(client: Any, graph: str, node_id: str, name: str) -> None:
    client._send(
        "AddNode",
        {
            "node_id": node_id,
            "properties_msgpack": msgpack.packb({"type": "Doc", "name": name}),
        },
        graph,
    )


def _deep(
    client: Any,
    graph: str,
    text: str = "how do replicas recover",
    perspectives: int | None = None,
) -> dict:
    params: dict[str, Any] = {
        "keywords": ["replica"],
        "query_embedding": [],
        "k": 5,
        "mode": "deep",
        "query_text": text,
    }
    if perspectives is not None:
        params["perspectives"] = perspectives
    return _decode(client._send("Discover", params, graph))


def _feedback_round(client: Any, graph: str) -> dict:
    return _decode(
        client._send(
            "RetrievalRound",
            {
                "request": {
                    "plan": {"ops": [{"Scan": {"label": "Doc"}}]},
                    "corpus_revision": "c1",
                    "model_revision": "m1",
                    "feedback": {
                        "feedback": {
                            "original_query": "replica recovery",
                            "round": 1,
                            "corpus_revision": "c1",
                            "model_revision": "m1",
                            "perspectives": [],
                            "documents": [{"document_id": "d1", "relevance": 0.9}],
                            "terms": [
                                {
                                    "term": "wal",
                                    "tier": "reinforce",
                                    "weight": 0.5,
                                    "evidence_document_ids": ["d1"],
                                }
                            ],
                            "limits": {
                                "max_rounds": 4,
                                "max_queries": 3,
                                "max_terms": 8,
                                "max_tokens": 1000,
                                "max_inference_calls": 2,
                            },
                        }
                    },
                }
            },
            graph,
        )
    )


@pytest.fixture(scope="module")
def stub_engine(tmp_path_factory):
    stub = ChatStub(ANSWER)
    with served_engine(tmp_path_factory, stub) as sock:
        yield sock, stub
    stub.close()


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R651.7")
def test_expansion_generation_with_scripted_provider(stub_engine) -> None:
    """Verifies MEDULLA-FEDERATED-QUERY-R651.7."""
    sock, _ = stub_engine
    client = connect(sock)
    graph = f"gen-{uuid.uuid4().hex[:8]}"
    client.tenants.create(graph)
    try:
        _doc(client, graph, "d1", "replica notes")
        plan = _deep(client, graph)["plan"]
        assert [e["kind"] for e in plan["expansions"]] == [
            "hypothetical",
            "sub_query",
            "sub_query",
        ]
        assert len({e["digest"] for e in plan["expansions"]}) == 3
    finally:
        client.tenants.delete(graph)


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R651.3")
def test_one_port_serves_discover_and_feedback(stub_engine) -> None:
    """Verifies MEDULLA-FEDERATED-QUERY-R651.3."""
    sock, stub = stub_engine
    client = connect(sock)
    graph = f"port-{uuid.uuid4().hex[:8]}"
    client.tenants.create(graph)
    try:
        _doc(client, graph, "d1", "replica notes")
        before = stub.calls
        _deep(client, graph)
        assert stub.calls == before + 1
        round_out = _feedback_round(client, graph)
        assert stub.calls == before + 2, "the feedback operator asks the same port"
        assert len(round_out["feedback"]["perspectives"]) == 3
    finally:
        client.tenants.delete(graph)


# proves R651.5: Evidence
@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R651.5")
def test_analysis_and_expansion_evidence(stub_engine) -> None:
    """Verifies MEDULLA-FEDERATED-QUERY-R651.5.

    A deep request over a graph whose edges carry `owns` returns the parsed filters and
    the relational intent in `plan.analysis`, and every expansion's digest, kind,
    provider id and provider revision in `plan.expansions`. A standard request plans
    nothing.
    """
    sock, _ = stub_engine
    client = connect(sock)
    graph = f"evi-{uuid.uuid4().hex[:8]}"
    client.tenants.create(graph)
    try:
        _doc(client, graph, "d1", "replica notes")
        _doc(client, graph, "d2", "team notes")
        client._send(
            "AddEdge",
            {
                "source_id": "d2",
                "target_id": "d1",
                "properties_msgpack": msgpack.packb({"relationship": "owns"}),
            },
            graph,
        )
        plan = _deep(client, graph, text="type:Doc after:2026-01-01 team owns replica")[
            "plan"
        ]
        assert plan["analysis"]["filters"] == {
            "types": ["Doc"],
            "sources": [],
            "tags": [],
            "after": "2026-01-01",
        }
        assert plan["analysis"]["intent"] == {
            "subject": "team",
            "relation": "owns",
            "object": "replica",
        }
        assert plan["expansions"]
        for item in plan["expansions"]:
            assert len(item["digest"]) == 64
            assert item["kind"] in {"hypothetical", "sub_query", "perspective"}
            assert item["provider_id"]
            assert item["provider_revision"]
        no_relation = _deep(client, graph, text="team replica")["plan"]
        # `intent` is omitted from the wire when the analysis reads no relation
        # (MEDULLA-FEDERATED-QUERY-R651.5): absence is the None reading.
        assert no_relation["analysis"].get("intent") is None
        standard = _decode(
            client._send(
                "Discover",
                {"keywords": ["replica"], "query_embedding": [], "k": 5},
                graph,
            )
        )["plan"]
        assert "analysis" not in standard or standard["analysis"] is None
    finally:
        client.tenants.delete(graph)


# proves R651.6: Hot-path proof
@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R651.6")
def test_filters_intent_and_expansion(stub_engine) -> None:
    """Verifies MEDULLA-FEDERATED-QUERY-R651.6: served `Discover` mode `deep` hot path.

    One deep request returns the filters, the relational intent and the scripted
    expansions
    together, asking the provider once.
    """
    sock, stub = stub_engine
    client = connect(sock)
    graph = f"hot-{uuid.uuid4().hex[:8]}"
    client.tenants.create(graph)
    try:
        _doc(client, graph, "d1", "replica notes")
        _doc(client, graph, "d2", "team notes")
        client._send(
            "AddEdge",
            {
                "source_id": "d2",
                "target_id": "d1",
                "properties_msgpack": msgpack.packb({"relationship": "owns"}),
            },
            graph,
        )
        before = stub.calls
        plan = _deep(client, graph, text="type:Doc after:2026-01-01 team owns replica")[
            "plan"
        ]
        assert stub.calls == before + 1
        assert plan["analysis"]["filters"]["types"] == ["Doc"]
        assert plan["analysis"]["filters"]["after"] == "2026-01-01"
        assert plan["analysis"]["intent"]["relation"] == "owns"
        assert [e["kind"] for e in plan["expansions"]] == [
            "hypothetical",
            "sub_query",
            "sub_query",
        ]
    finally:
        client.tenants.delete(graph)


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R651.4")
def test_expansion_refusals(tmp_path_factory) -> None:
    """Verifies MEDULLA-FEDERATED-QUERY-R651.4.

    Each code is refused with its own typed wire code, and a refusal runs no retrieval:
    the scripted chat endpoint is never asked and no hits come back.
    """
    stub = ChatStub(ANSWER)
    try:
        with served_engine(tmp_path_factory, stub) as sock:
            client = connect(sock)
            graph = f"ref-{uuid.uuid4().hex[:8]}"
            client.tenants.create(graph)
            try:
                _doc(client, graph, "d1", "replica notes")
                before = stub.calls
                with pytest.raises(EngineResponseError) as long_text:
                    _deep(client, graph, text="x" * 2049)
                assert long_text.value.code == "QUERY_TEXT_TOO_LONG"
                with pytest.raises(EngineResponseError) as fanout:
                    _deep(client, graph, perspectives=9)
                assert fanout.value.code == "EXPANSION_FANOUT_EXCEEDED"
                with pytest.raises(EngineResponseError) as nl_long:
                    client._send("NlQuery", {"text": "y" * 2049, "graph": graph}, graph)
                assert nl_long.value.code == "QUERY_TEXT_TOO_LONG"
                assert stub.calls == before, (
                    "a refusal asks no provider and plans nothing"
                )
                # A within-bounds explicit count still retrieves.
                ok = _deep(client, graph, perspectives=3)
                assert ok["plan"]["expansions"], "the bounded request runs"
                assert stub.calls == before + 1
            finally:
                client.tenants.delete(graph)
    finally:
        stub.close()

    # No provider configured: an explicit expansion demand refuses with the port's code.
    with served_engine(tmp_path_factory, None) as sock:
        client = connect(sock)
        graph = f"unc-{uuid.uuid4().hex[:8]}"
        client.tenants.create(graph)
        try:
            _doc(client, graph, "d1", "replica notes")
            with pytest.raises(EngineResponseError) as unconfigured:
                _deep(client, graph, perspectives=3)
            assert unconfigured.value.code == "EXPANSION_PROVIDER_UNCONFIGURED"
            with pytest.raises(EngineResponseError) as planner:
                _deep(client, graph)
            assert planner.value.code == "DISCOVER_PLANNER_UNCONFIGURED"
        finally:
            client.tenants.delete(graph)

    # A failing provider: the refusal carries its error text, and no hit is returned.
    failing = ChatStub(None, status=500)
    try:
        with served_engine(tmp_path_factory, failing) as sock:
            client = connect(sock)
            graph = f"fail-{uuid.uuid4().hex[:8]}"
            client.tenants.create(graph)
            try:
                _doc(client, graph, "d1", "replica notes")
                with pytest.raises(EngineResponseError) as failed:
                    _deep(client, graph, perspectives=3)
                assert failed.value.code == "EXPANSION_PROVIDER_FAILED"
                assert failed.value.detail, "the provider error text is carried"
                # Without an explicit demand the default plan still degrades (R090.4).
                degraded = _deep(client, graph)
                assert degraded["plan"]["degraded"]["state"] == "provider_failed"
            finally:
                client.tenants.delete(graph)
    finally:
        failing.close()
