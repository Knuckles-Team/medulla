"""A name that does not exist and a malformed argument refuse with a declared code.

A name the caller has no share in answers as a name nothing has, so no refusal tells
that the thing exists (MEDULLA-IDENTITY-R779).
"""

from __future__ import annotations

import uuid
from collections.abc import Iterator
from typing import Any

import pytest

from identity.row_sight_setup import GRAPH, MARKING, RowSightSetup, row_sight_setup
from medulla.client import EngineResponseError, SyncMedullaClient

pytestmark = pytest.mark.spec("MEDULLA-IDENTITY-R779")

ABSENT = "never-written"
CLASSIFY: dict[str, Any] = {
    "x": [],
    "source": None,
    "plan": None,
    "y": [],
    "algorithm": "gaussiannb",
    "k": 1,
    "alpha": 1.0,
    "lr": 0.1,
    "epochs": 1,
    "l2": 0.0,
    "c": 1.0,
}
PLAN = {"ops": [{"Scan": {"label": "Doc"}}]}


def _sparql(query: str) -> dict[str, Any]:
    return {"query": query}


#: What the engine's own identity asks for, and the code of the refusal.
REFUSED: dict[str, tuple[str, dict[str, Any], str]] = {
    "argument map": ("ArgumentMapGet", {"map_id": ABSENT}, "ARGUMENT_MAP_NOT_FOUND"),
    "argument map evaluation": (
        "ArgumentMapEvaluate",
        {"map_id": ABSENT, "semantics": "grounded", "node_budget": None},
        "ARGUMENT_MAP_NOT_FOUND",
    ),
    "blob digest": ("BlobFetchBegin", {"digest": ABSENT}, "INVALID_ARGUMENT"),
    "blob": ("BlobFetchBegin", {"digest": "0" * 64}, "BLOB_NOT_FOUND"),
    "blob chunk": ("BlobChunkGet", {"cursor": 2**40, "idx": 0}, "CURSOR_INVALID"),
    "blob end": ("BlobFetchEnd", {"cursor": 2**40}, "CURSOR_INVALID"),
    "bundle": (
        "BundleExport",
        {"graphs": [], "include_embeddings": False, "include_documents": False},
        "PARAMETER_INVALID",
    ),
    "feed": (
        "CdcRead",
        {"graph": ABSENT, "from_seq": 0, "limit": 1},
        "GRAPH_NOT_FOUND",
    ),
    "fired triggers": (
        "FiredTriggers",
        {"graph": ABSENT, "from_seq": 0, "limit": 1},
        "GRAPH_NOT_FOUND",
    ),
    "triggers": ("ListTriggers", {"graph": ABSENT}, "GRAPH_NOT_FOUND"),
    "watch": (
        "Watch",
        {"graph": ABSENT, "from_seq": 0, "label": "", "timeout_ms": 1},
        "GRAPH_NOT_FOUND",
    ),
    "difference": ("DiffAgainst", {"other_graph": ABSENT}, "GRAPH_NOT_FOUND"),
    "channel members": (
        "GetChannelMembers",
        {"channel_id": ABSENT},
        "CHANNEL_NOT_FOUND",
    ),
    "channel messages": (
        "GetChannelMessages",
        {"channel_id": ABSENT, "limit": 1},
        "CHANNEL_NOT_FOUND",
    ),
    "continuous query": (
        "ReadContinuousQuery",
        {"name": ABSENT},
        "CONTINUOUS_QUERY_NOT_FOUND",
    ),
    "edge index": (
        "EdgeSearch",
        {
            "request": {
                "index": ABSENT,
                "purpose": "test",
                "query": {"kind": "text", "text": "a"},
                "k": 1,
            }
        },
        "EDGE_INDEX_NOT_FOUND",
    ),
    "view": ("PlanMatViewGet", {"name": ABSENT}, "MATVIEW_UNKNOWN"),
    "training set": ("MineClassifyFit", CLASSIFY, "INVALID_ARGUMENT"),
    "model": (
        "MiningPipelineCompare",
        {"name": ABSENT, "version_a": 1, "version_b": 2},
        "MINING_MODEL_NOT_FOUND",
    ),
    "served model": (
        "MiningPipelineEvaluate",
        {"name": ABSENT, "version": 0, "source": None, "x": [], "y": []},
        "MINING_MODEL_NOT_FOUND",
    ),
    "query text": ("Sparql", _sparql("SELECT nothing"), "INVALID_ARGUMENT"),
    "dataset query text": (
        "Sparql",
        _sparql("SELECT * FROM <a> WHERE { ?s ?p"),
        "INVALID_ARGUMENT",
    ),
    "mapping": (
        "SparqlVirtual",
        {
            "query": "SELECT * WHERE { ?s ?p ?o }",
            "mapping": "NOTHING",
            "tables": [],
            "external_sources": [],
        },
        "INVALID_ARGUMENT",
    ),
    "left points": (
        "TsAsofJoin",
        {"series_id": ABSENT, "left_ts_msgpack": b"\xc1", "tolerance": 1},
        "INVALID_ARGUMENT",
    ),
    "aggregate": (
        "TsWindow",
        {"series_id": ABSENT, "from": 0, "to": 1, "width": 1, "agg": "nothing"},
        "INVALID_ARGUMENT",
    ),
    "transaction": (
        "TxnUnifiedQuery",
        {"txn_id": ABSENT, "plan": PLAN, "latency_class": "interactive"},
        "ACCESS_DENIED",
    ),
    "statement": (
        "TxnUql",
        {"txn_id": ABSENT, "text": "NOTHING", "params": {}},
        "UQL_UNKNOWN_STAGE",
    ),
}


@pytest.fixture(scope="module")
def rows() -> Iterator[RowSightSetup]:
    with row_sight_setup() as setup:
        yield setup


def _refusal(
    client: SyncMedullaClient, method: str, params: dict[str, Any], graph: str = GRAPH
) -> EngineResponseError:
    with pytest.raises(EngineResponseError) as refused:
        client._send(method, params, graph)
    return refused.value


@pytest.mark.parametrize("case", REFUSED)
def test_a_refusal_names_a_declared_code(rows: RowSightSetup, case: str) -> None:
    method, params, code = REFUSED[case]
    assert _refusal(rows.system, method, params).code == code


def test_statements_that_can_not_be_read_are_a_malformed_argument(
    rows: RowSightSetup,
) -> None:
    """Also when they are staged in a transaction (MEDULLA-IDENTITY-R779)."""
    txn = rows.system.txn.begin(graph=GRAPH)
    try:
        for stage in (rows.system.txn.axiom, rows.system.txn.construct):
            with pytest.raises(EngineResponseError) as refused:
                stage(txn, "<no statement", graph=GRAPH)
            assert refused.value.code == "INVALID_ARGUMENT"
    finally:
        rows.system.txn.rollback(txn)


#: The reads that name a graph in a parameter.
NAMED_GRAPH: dict[str, Any] = {
    "BundleExport": lambda g: {
        "graphs": [g],
        "include_embeddings": False,
        "include_documents": False,
    },
    "CdcRead": lambda g: {"graph": g, "from_seq": 0, "limit": 1},
    "DiffAgainst": lambda g: {"other_graph": g},
    "FiredTriggers": lambda g: {"graph": g, "from_seq": 0, "limit": 1},
    "ListTriggers": lambda g: {"graph": g},
    "SpecQuestion": lambda g: {
        "question": "unreachable_requirements",
        "subject": None,
        "graph": g,
    },
    "SpecStatus": lambda g: {
        "repo": "repo",
        "rev": "0" * 40,
        "spec_id": None,
        "graph": g,
    },
    "Watch": lambda g: {"graph": g, "from_seq": 0, "label": "", "timeout_ms": 1},
}


@pytest.fixture(scope="module")
def foreign_graph(rows: RowSightSetup) -> Iterator[str]:
    """A graph the reader has no share in."""
    name = f"foreign-{uuid.uuid4().hex}"
    rows.system.tenants.create(name)
    try:
        yield name
    finally:
        rows.system.tenants.delete(name)


@pytest.mark.parametrize("method", NAMED_GRAPH)
def test_a_graph_of_others_answers_as_an_absent_one(
    rows: RowSightSetup, foreign_graph: str, method: str
) -> None:
    def ask(graph: str) -> str:
        return str(_refusal(rows.reader, method, NAMED_GRAPH[method](graph))).replace(
            graph, "<graph>"
        )

    absent = f"foreign-{uuid.uuid4().hex}"
    assert ask(foreign_graph) == ask(absent)
    assert ask(absent).startswith("ACCESS_DENIED")


def test_check_access_of_a_graph_of_others_answers_as_of_an_absent_one(
    rows: RowSightSetup, foreign_graph: str
) -> None:
    def ask(graph: str) -> str:
        params = {"agent_id": ABSENT, "access": "read"}
        refused = _refusal(rows.reader, "CheckAccess", params, graph)
        return str(refused).replace(graph, "<graph>")

    assert ask(foreign_graph) == ask(f"foreign-{uuid.uuid4().hex}")


def test_a_transaction_of_others_answers_as_an_unknown_one(rows: RowSightSetup) -> None:
    def ask(txn: str) -> str:
        params = {"txn_id": txn, "plan": PLAN, "latency_class": "interactive"}
        return str(_refusal(rows.reader, "TxnUnifiedQuery", params))

    txn = rows.author.txn.begin()
    try:
        assert ask(txn) == ask(ABSENT)
    finally:
        rows.author.txn.rollback(txn)


def test_a_closed_record_answers_as_an_absent_one(rows: RowSightSetup) -> None:
    """A map and a model that carry a marking the reader lacks."""
    word = rows.word
    closed = {"_markings": [MARKING], "_shared_scope": "org"}
    nodes = {
        f"argument_map:{word}": {"type": "ArgumentMap", "json": "{}"},
        f"model:{word}:v1": {"type": "Model", "name": word, "version": 1},
    }
    for node, properties in nodes.items():
        rows.author.nodes.add(node, {**properties, **closed})
    try:

        def ask(method: str, name: str, params: dict[str, Any]) -> str:
            return str(_refusal(rows.reader, method, params)).replace(name, "<name>")

        for method, params_of in {
            "ArgumentMapGet": lambda n: {"map_id": n},
            "MiningPipelineCompare": lambda n: {
                "name": n,
                "version_a": 1,
                "version_b": 1,
            },
            "MiningPipelineServe": lambda n: {"name": n, "version": 1},
            "MiningPipelinePredict": lambda n: {
                "name": n,
                "version": 1,
                "source": None,
                "x": [[0.0]],
                "writeback": True,
            },
        }.items():
            answers = {ask(method, n, params_of(n)) for n in (word, ABSENT)}
            assert len(answers) == 1, answers
            assert "_NOT_FOUND" in answers.pop()
    finally:
        for node in nodes:
            rows.author.nodes.remove(node)
