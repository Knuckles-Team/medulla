"""Served corpus retrieval (MEDULLA-FEDERATED-QUERY-R653.3, R653.8 to R653.10).

`CorpusRetrieve` reads the caller's projected graph in one closed mode: grep,
entity neighbourhood, session history or answer lineage.
"""

from __future__ import annotations

import json
import os
import re
import uuid
from pathlib import Path
from typing import Any

import msgpack
import pytest
from conftest import request_context

_ROOT = Path(__file__).resolve().parents[2]


def _client() -> Any:
    from medulla.client import SyncMedullaClient

    return SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(),
    )


def _node(client: Any, graph: str, node_id: str, props: dict[str, Any]) -> None:
    client._send(
        "AddNode",
        {"node_id": node_id, "properties_msgpack": msgpack.packb(props)},
        graph,
    )


def _edge(
    client: Any, graph: str, src: str, tgt: str, relationship: str, weight: float = 1.0
) -> None:
    client._send(
        "AddEdge",
        {
            "source_id": src,
            "target_id": tgt,
            "properties_msgpack": msgpack.packb(
                {"relationship": relationship, "weight": weight}
            ),
        },
        graph,
    )


def _retrieve(client: Any, graph: str, **request: Any) -> dict[str, Any]:
    result = client._send("CorpusRetrieve", {"request": request}, graph)
    if isinstance(result, (bytes, bytearray)):
        result = msgpack.unpackb(result, raw=False)
    return result


def _fixture(client: Any, graph: str) -> None:
    _node(client, graph, "f1", {"type": "File", "body": "alpha\nfn main() {}"})
    _node(client, graph, "f2", {"type": "File", "body": "fn helper() {}"})
    _node(client, graph, "d1", {"type": "Doc", "body": "fn in a doc"})
    for ordinal, text in ((2, "second turn mentions Needle"), (1, "first turn")):
        _node(
            client,
            graph,
            f"turn-{ordinal}",
            {
                "type": "TranscriptTurn",
                "session_id": "sess-1",
                "ordinal": ordinal,
                "role": "user",
                "content": text,
            },
        )
    _node(
        client,
        graph,
        "turn-x",
        {
            "type": "TranscriptTurn",
            "session_id": "sess-2",
            "ordinal": 1,
            "role": "user",
            "content": "needle",
        },
    )
    for node in ("hub", "near-a", "near-b", "far"):
        _node(client, graph, node, {"type": "Entity", "name": node})
    _edge(client, graph, "hub", "near-a", "MENTIONS", 0.9)
    _edge(client, graph, "hub", "near-b", "MENTIONS", 0.4)
    _edge(client, graph, "near-a", "far", "MENTIONS", 0.7)
    for node in ("answer", "src-a", "src-b", "deep", "aside"):
        _node(client, graph, node, {"type": "Artifact", "name": node})
    _edge(client, graph, "answer", "src-a", "DERIVED_FROM")
    _edge(client, graph, "answer", "src-b", "CITES")
    _edge(client, graph, "src-a", "deep", "GENERATED_BY")
    _edge(client, graph, "deep", "answer", "CITES")
    # The unrelated edge lineage skips. It ends outside the entity cluster: the
    # neighbourhood walk is undirected, so an edge into `hub` would pull the
    # lineage nodes into hub's two-hop neighbours at the default weight 1.0.
    _edge(client, graph, "answer", "aside", "RELATED_TO")


def _with_graph(body: Any) -> None:
    graph = f"corpus-{uuid.uuid4().hex[:8]}"
    client = _client()
    client.tenants.create(graph)
    try:
        _fixture(client, graph)
        body(client, graph)
    finally:
        client.tenants.delete(graph)
        client.close()


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R653.8")
def test_entity_mode(start_medulla_server) -> None:
    """Verifies MEDULLA-FEDERATED-QUERY-R653.8: neighbours by weight then id."""

    def body(client: Any, graph: str) -> None:
        rows = _retrieve(client, graph, mode="entity", entity="hub")["entity"]
        assert rows["entity"] == "hub"
        ids = [n["node_id"] for n in rows["neighbours"]]
        assert ids[0] == "near-a" and "near-b" in ids and "far" in ids
        assert "hub" not in ids
        assert all(n["relationship"] for n in rows["neighbours"])
        assert (
            len(
                _retrieve(client, graph, mode="entity", entity="hub", limit=1)[
                    "entity"
                ]["neighbours"]
            )
            == 1
        )

    _with_graph(body)


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R653.9")
def test_session_mode(start_medulla_server) -> None:
    """Verifies MEDULLA-FEDERATED-QUERY-R653.9: ordinal order, literal filter."""

    def body(client: Any, graph: str) -> None:
        turns = _retrieve(client, graph, mode="session", session_id="sess-1")["session"]
        assert [t["ordinal"] for t in turns] == [1, 2]
        assert all(
            t["session_id"] == "sess-1" and len(t["snippet"]) <= 200 for t in turns
        )
        found = _retrieve(
            client, graph, mode="session", session_id="sess-1", pattern="NEEDLE"
        )["session"]
        assert [t["ordinal"] for t in found] == [2]

    _with_graph(body)


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R653.10")
def test_lineage_mode(start_medulla_server) -> None:
    """Verifies MEDULLA-FEDERATED-QUERY-R653.10: shortest paths, cycles never repeat."""

    def body(client: Any, graph: str) -> None:
        paths = _retrieve(client, graph, mode="lineage", answer_ref="answer")["lineage"]
        reached = [p["hops"][-1]["node_id"] for p in paths]
        assert reached == ["src-a", "src-b", "deep"], (
            "the cycle to answer and the unrelated edge are skipped"
        )
        assert [h["relationship"] for h in paths[2]["hops"]] == [
            "DERIVED_FROM",
            "GENERATED_BY",
        ]
        assert (
            len(
                _retrieve(client, graph, mode="lineage", answer_ref="answer", limit=2)[
                    "lineage"
                ]
            )
            == 2
        )

    _with_graph(body)


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R653.3")
def test_method_reaches_each_mode(start_medulla_server) -> None:
    """Verifies MEDULLA-FEDERATED-QUERY-R653.3: served rows match each mode."""

    def body(client: Any, graph: str) -> None:
        matches = _retrieve(
            client, graph, mode="grep", pattern=r"fn \w+", label="File"
        )["matches"]
        assert [(m["node_id"], m["line"]) for m in matches] == [("f1", 2), ("f2", 1)]
        assert matches[0]["start"] == 0 and matches[0]["end"] == 7
        assert all(m["snippet"] for m in matches)
        everything = _retrieve(client, graph, mode="grep", pattern="fn")["matches"]
        assert {m["node_id"] for m in everything} == {"f1", "f2", "d1"}
        with pytest.raises(Exception, match="CORPUS_REGEX_TOO_COMPLEX"):
            _retrieve(client, graph, mode="grep", pattern="(?=a)a")
        with pytest.raises(Exception, match="INVALID_ARGUMENT"):
            _retrieve(client, graph, mode="entity")
        # Nothing is written: a second read answers the same.
        assert (
            _retrieve(client, graph, mode="grep", pattern="fn")["matches"] == everything
        )

    _with_graph(body)
    # One implementation per mode: the handler dispatches to the shared retrieval,
    # and the breadth-first walk lives once in the shared view — neither mode
    # implementation is defined by the handler itself.
    handler = (
        _ROOT
        / "crates/medulla-h-query-read-explain-handlers/src/query/corpus_retrieve.rs"
    ).read_text()
    view = (_ROOT / "crates/medulla-plan/src/corpus_core_view.rs").read_text()
    assert "dispatch(" in handler and "expand_hops(" in view
    assert not re.search(
        r"fn\s+(grep_corpus|entity_context|session_hits|lineage_path)", handler
    )


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R653.4")
def test_corpus_refusals(start_medulla_server) -> None:
    """Verifies MEDULLA-FEDERATED-QUERY-R653.4: each code, no rows, tenant scoped."""
    other = f"corpus-other-{uuid.uuid4().hex[:8]}"

    def body(client: Any, graph: str) -> None:
        with pytest.raises(Exception, match="CORPUS_REGEX_TOO_COMPLEX"):
            _retrieve(client, graph, mode="grep", pattern="a" * 1025)
        # An unknown mode does not decode as a typed request, so the client
        # refuses it before sending, exactly as the engine would.
        with pytest.raises(ValueError, match="unknown variant `guess`"):
            _retrieve(client, graph, mode="guess")
        # A chain longer than `retrieval.lineage_depth` (default 8 hops).
        for n in range(12):
            _node(client, graph, f"chain-{n}", {"type": "Artifact", "name": f"c{n}"})
        for n in range(11):
            _edge(client, graph, f"chain-{n}", f"chain-{n + 1}", "DERIVED_FROM")
        with pytest.raises(Exception, match="CORPUS_LINEAGE_TOO_DEEP"):
            _retrieve(client, graph, mode="lineage", answer_ref="chain-0")
        # The other tenant's rows are not in this caller's core.
        client.tenants.create(other)
        try:
            _node(client, other, "secret", {"type": "Entity", "name": "secret"})
            _node(
                client,
                other,
                "secret-turn",
                {
                    "type": "TranscriptTurn",
                    "session_id": "sess-secret",
                    "ordinal": 1,
                    "role": "user",
                    "content": "hidden",
                },
            )
            with pytest.raises(Exception, match="CORPUS_SCOPE_DENIED"):
                _retrieve(client, graph, mode="entity", entity="secret")
            with pytest.raises(Exception, match="CORPUS_SCOPE_DENIED"):
                _retrieve(client, graph, mode="session", session_id="sess-secret")
        finally:
            client.tenants.delete(other)
        # Nothing was written: the fixture reads as before.
        assert len(_retrieve(client, graph, mode="grep", pattern="fn")["matches"]) == 3

    _with_graph(body)


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R653.5")
def test_corpus_evidence(start_medulla_server) -> None:
    """Verifies MEDULLA-FEDERATED-QUERY-R653.5: every evidence field, per mode."""

    def body(client: Any, graph: str) -> None:
        grep = _retrieve(client, graph, mode="grep", pattern="fn")
        evidence = grep["evidence"]
        assert evidence["mode"] == "grep"
        assert evidence["matches"] == len(grep["matches"]) == 3
        assert evidence["scanned_nodes"] >= 3
        assert evidence["visibility_filter"] == "caller-row-projection"
        assert evidence["visited_entities"] == 0 and evidence["lineage_hops"] == 0

        entity = _retrieve(client, graph, mode="entity", entity="hub")
        assert entity["evidence"]["mode"] == "entity"
        assert entity["evidence"]["visited_entities"] == len(
            entity["entity"]["neighbours"]
        )

        lineage = _retrieve(client, graph, mode="lineage", answer_ref="answer")
        assert lineage["evidence"]["mode"] == "lineage"
        assert lineage["evidence"]["lineage_hops"] == 2
        assert lineage["evidence"]["matches"] == len(lineage["lineage"])

        session = _retrieve(client, graph, mode="session", session_id="sess-1")
        assert session["evidence"]["scanned_nodes"] == 2
        assert session["evidence"]["matches"] == 2

    _with_graph(body)


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R653.6")
def test_each_mode_is_served(start_medulla_server) -> None:
    """Verifies MEDULLA-FEDERATED-QUERY-R653.6: all four modes are served."""

    def body(client: Any, graph: str) -> None:
        grep = _retrieve(client, graph, mode="grep", pattern=r"fn \w+", label="File")
        assert [(m["node_id"], m["line"]) for m in grep["matches"]] == [
            ("f1", 2),
            ("f2", 1),
        ]
        entity = _retrieve(client, graph, mode="entity", entity="hub")
        assert entity["entity"]["neighbours"][0]["node_id"] == "near-a"
        session = _retrieve(client, graph, mode="session", session_id="sess-1")
        assert [t["ordinal"] for t in session["session"]] == [1, 2]
        lineage = _retrieve(client, graph, mode="lineage", answer_ref="answer")
        assert [p["hops"][-1]["node_id"] for p in lineage["lineage"]] == [
            "src-a",
            "src-b",
            "deep",
        ]
        for mode, result in (
            ("grep", grep),
            ("entity", entity),
            ("session", session),
            ("lineage", lineage),
        ):
            assert result["evidence"]["mode"] == mode
        # The hot-path gate is the criterion bench with its committed keys.
        thresholds = json.loads(
            (_ROOT / "crates/medulla-plan/benches/thresholds.json").read_text()
        )
        assert thresholds["latency_p50_ns_max"]["corpus_grep_1m"] == 4_000_000
        assert thresholds["latency_p99_ns_max"]["corpus_grep_1m"] == 20_000_000
        assert (_ROOT / "crates/medulla-plan/benches/corpus_retrieval.rs").is_file()

    _with_graph(body)


def _fact(
    client: Any,
    graph: str,
    *,
    key: str,
    subject: str,
    predicate: str,
    obj: str,
    document: str,
    start: int,
    end: int,
) -> None:
    """The nodes one admitted fact leaves: edge, provenance, claim and its atom."""
    _edge(client, graph, subject, obj, predicate)
    _node(
        client,
        graph,
        f"fact_provenance:{key}",
        {
            "type": "FactProvenance",
            "subject": subject,
            "predicate": predicate,
            "object": obj,
            "claim_ids": [f"candidate_claim:{key}"],
            "provenance_keys": [f"{document}#{start}-{end}"],
            "confidence": 0.8,
        },
    )
    _node(
        client,
        graph,
        f"candidate_claim:{key}",
        {"type": "CandidateClaim", "documents": [document]},
    )
    _node(
        client,
        graph,
        f"knowledge_atom:{key}",
        {
            "type": "KnowledgeAtom",
            "atom_id": key,
            "kind": "fact",
            "text": f"{subject} {predicate} {obj}",
            "provenance_key": f"{document}#{start}-{end}",
        },
    )
    _edge(client, graph, f"knowledge_atom:{key}", f"candidate_claim:{key}", "atom_of")


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R653.12")
def test_entity_question_returns_passages(start_medulla_server) -> None:
    """Verifies MEDULLA-FEDERATED-QUERY-R653.12: entities with their passages."""
    documents = {
        "doc-1": "Fitzwilliam Darcy befriended Charles Bingley at Netherfield.",
        "doc-2": "Mr. Darcy married Elizabeth Bennet after Wickham left Meryton.",
    }
    darcy, mr_darcy = "uptime:darcy", "container_manager:mr-darcy"

    def span(document: str, needle: str) -> tuple[int, int]:
        start = documents[document].index(needle)
        return start, start + len(needle)

    def body(client: Any, graph: str) -> None:
        for doc_id, text in documents.items():
            _node(client, graph, doc_id, {"type": "Document", "body": text})
        # The two names of one man are records of two applications, so only the
        # approved path may link them.
        mention = {
            "type": "Person",
            "name": "Fitzwilliam Darcy",
            "host": "darcy.example",
        }
        _node(client, graph, darcy, mention)
        _node(client, graph, mr_darcy, mention)
        for entity, name in (
            ("bingley", "Charles Bingley"),
            ("elizabeth", "Elizabeth Bennet"),
            ("wickham", "George Wickham"),
        ):
            _node(client, graph, entity, {"type": "Man", "name": name})
        start, end = span("doc-1", "Fitzwilliam Darcy befriended Charles Bingley")
        _fact(
            client,
            graph,
            key="f1",
            subject=darcy,
            predicate="hasFriend",
            obj="bingley",
            document="doc-1",
            start=start,
            end=end,
        )
        start, end = span("doc-2", "Mr. Darcy married Elizabeth Bennet")
        _fact(
            client,
            graph,
            key="f2",
            subject=mr_darcy,
            predicate="marriedTo",
            obj="elizabeth",
            document="doc-2",
            start=start,
            end=end,
        )
        start, end = span("doc-2", "Wickham left Meryton")
        _fact(
            client,
            graph,
            key="f3",
            subject="wickham",
            predicate="leftTown",
            obj="elizabeth",
            document="doc-2",
            start=start,
            end=end,
        )
        # The second mention is linked to the first: one entity, two names.
        client._send(
            "ApproveEntityLink",
            {
                "left": {"application": "uptime", "entity_id": "darcy"},
                "right": {"application": "container_manager", "entity_id": "mr-darcy"},
            },
            graph,
        )

        # One question, no entity named: the hybrid ranking seeds the walk.
        answer = _retrieve(
            client, graph, mode="entity", pattern="Darcy and Wickham", passage_limit=5
        )["entity"]
        reached = {n["node_id"] for n in answer["neighbours"]}
        assert {"bingley", "elizabeth"} <= reached
        passages = answer["passages"]
        assert {p["atom_id"] for p in passages} == {"f1", "f2", "f3"}, (
            "a passage per fact"
        )
        for passage in passages:
            document = documents[passage["document_id"]]
            assert (
                document[passage["span_start"] : passage["span_end"]] == passage["text"]
            ), "the span re-extracts from the stored document text"
            assert passage["fact"], "the fact is apart from the sentence"
            assert passage.get("derived") is None
        linked = [
            p
            for p in passages
            if darcy in p["via"]
            and mr_darcy in p["via"]
            and abs(p["via"].index(darcy) - p["via"].index(mr_darcy)) == 1
        ]
        assert linked, "a linked mention's passage arrives over the owl:sameAs hop"
        # `passage_limit` bounds the list and 0 returns none.
        capped = _retrieve(client, graph, mode="entity", entity=darcy, passage_limit=1)[
            "entity"
        ]
        assert len(capped["passages"]) == 1
        none = _retrieve(client, graph, mode="entity", entity=darcy, passage_limit=0)[
            "entity"
        ]
        assert none.get("passages", []) == []

    _with_graph(body)
