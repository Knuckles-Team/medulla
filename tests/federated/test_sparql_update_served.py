"""MEDULLA-FEDERATED-QUERY-R707.2 / R707.3 served acceptance: SPARQL 1.1
Update and the Graph Store verbs over the one served commit path.

Consumer of record (R707.3): arbora's ``/sparql`` route (ARBORA-OPS-R857.1)
-> the ``medulla.query`` client -> served ``Method::ApplyMutation`` with
event type ``SPARQL_HTTP_UPDATE_EVENT`` -> ``dispatch_sparql_http_update`` ->
``coordinated_sparql_http_update`` (one atomic ``MutationBatch``). The Graph
Store HTTP form maps its verbs to exactly these update queries for one named
graph — PUT = ``CLEAR DEFAULT; INSERT DATA`` (replace), POST = ``INSERT DATA``
(merge), DELETE = ``CLEAR DEFAULT`` (drop), GET = read — and re-enters
dispatch, so it shares this one commit path; there is no second update path.
"""

from __future__ import annotations

import pytest
from _sparql_solutions import solution_values

SPARQL_UPDATE_EVENT = "sparql_http_update_v1"


def _update(client, query: str) -> dict:
    """Apply one SPARQL 1.1 Update through the served coordinated path."""
    return client.apply_mutation(SPARQL_UPDATE_EVENT, query)


def _canon(value: str) -> str:
    """Canonicalize one row value (a bare IRI, the term's ``value``) to its bracketed
    IRI form."""
    return value if value.startswith("<") and value.endswith(">") else f"<{value}>"


def _triples(client) -> set[tuple[str, str, str]]:
    """The test's triples (subjects ex:a and ex:c) as canonical (s, p, o) values.

    Served SPARQL also merges every visible pack graph of the tenant into the
    default graph (MEDULLA-MEDIA-VOCAB-R655), so the read names the subjects
    this test writes instead of listing every triple.
    """
    rows = solution_values(
        client.rdf.sparql(
            "SELECT ?s ?p ?o WHERE "
            "{ VALUES ?s { <http://ex/a> <http://ex/c> } ?s ?p ?o }"
        )
    )
    return {(_canon(row["s"]), _canon(row["p"]), _canon(row["o"])) for row in rows}


# spec: MEDULLA-FEDERATED-QUERY-R707.3
@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R707.3")
def test_insert_then_select(clean_graph):
    """INSERT DATA via the served update event, then read it back with a served
    query."""
    report = _update(
        clean_graph, "INSERT DATA { <http://ex/a> <http://ex/p> <http://ex/b> }"
    )
    assert report["operations"] == 1
    assert report["inserted"] == 1

    rows = solution_values(
        clean_graph.rdf.sparql("SELECT ?o WHERE { <http://ex/a> <http://ex/p> ?o }")
    )
    assert [row["o"] for row in rows] == ["http://ex/b"]


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R707.2")
def test_graph_store_verbs(clean_graph):
    """The Graph Store verb mapping (read / replace / merge / drop) over one graph."""
    first = "<http://ex/a> <http://ex/p> <http://ex/b> ."
    second = "<http://ex/c> <http://ex/p> <http://ex/d> ."

    # Seed the graph, then PUT — replace: the prior content is dropped.
    _update(clean_graph, f"INSERT DATA {{ {first} }}")
    assert _triples(clean_graph) == {
        ("<http://ex/a>", "<http://ex/p>", "<http://ex/b>")
    }
    _update(clean_graph, f"CLEAR DEFAULT; INSERT DATA {{ {second} }}")
    assert _triples(clean_graph) == {
        ("<http://ex/c>", "<http://ex/p>", "<http://ex/d>")
    }

    # POST — merge: the body joins the existing content.
    _update(clean_graph, f"INSERT DATA {{ {first} }}")
    assert _triples(clean_graph) == {
        ("<http://ex/a>", "<http://ex/p>", "<http://ex/b>"),
        ("<http://ex/c>", "<http://ex/p>", "<http://ex/d>"),
    }

    # DELETE — drop: the graph's content is gone, and a served read agrees.
    _update(clean_graph, "CLEAR DEFAULT")
    assert _triples(clean_graph) == set()
    assert clean_graph.nodes.ids() == []


# spec: MEDULLA-FEDERATED-QUERY-R707.4
@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R707.4")
def test_update_refusals(clean_graph):
    """An update from a caller with no write access and a LOAD from a private address
    both refuse, and each leaves the store unchanged."""
    import asyncio
    import os
    import uuid

    from conftest import register_commons_agents, request_context

    from medulla.client import EngineResponseError, MedullaClient

    _update(clean_graph, "INSERT DATA { <http://ex/a> <http://ex/p> <http://ex/b> }")
    before = _triples(clean_graph)
    assert before

    # LOAD from a private address refuses through the shared outbound guard.
    for target in ("http://127.0.0.1/data.nt", "https://10.0.0.5/data.nt"):
        with pytest.raises(Exception) as refused:
            _update(clean_graph, f"LOAD <{target}> INTO GRAPH <http://ex/loaded>")
        assert "federation" in str(refused.value).lower() or "LOAD" in str(
            refused.value
        )
    assert _triples(clean_graph) == before

    # A caller that holds only read scope may not update.
    reader = f"sparql-reader-{uuid.uuid4().hex[:8]}"
    register_commons_agents(reader)

    async def attempt() -> str:
        client = await MedullaClient.connect(
            socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
            verified_context=request_context(agent_id=reader, scopes=["kg:read"]),
        )
        try:
            await client.apply_mutation(
                SPARQL_UPDATE_EVENT,
                "INSERT DATA { <http://ex/c> <http://ex/p> <http://ex/d> }",
            )
        except EngineResponseError as error:
            return str(error)
        finally:
            await client.close()
        return ""

    refusal = asyncio.run(attempt())
    assert refusal, "an update without write access must refuse"
    assert _triples(clean_graph) == before


# spec: MEDULLA-FEDERATED-QUERY-R707.5
@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R707.5")
def test_update_receipt_reads_back(clean_graph):
    """The report carries the SHA-256 of the request and the committed batch id."""
    import hashlib
    import re

    query = "INSERT DATA { <http://ex/a> <http://ex/p> <http://ex/b> }"
    report = _update(clean_graph, query)
    assert report["request_sha256"] == hashlib.sha256(query.encode()).hexdigest()
    assert re.fullmatch(r"[0-9a-f]{64}", report["request_sha256"])
    assert report["batch_id"]
    assert report["inserted"] == 1

    # The same text is the same digest; different text is a different one.
    again = _update(clean_graph, query)
    assert again["request_sha256"] == report["request_sha256"]
    other = _update(
        clean_graph, "INSERT DATA { <http://ex/c> <http://ex/p> <http://ex/d> }"
    )
    assert other["request_sha256"] != report["request_sha256"]


# spec: MEDULLA-UNIFIED-DATA-PLANE-R794.3
@pytest.mark.spec("MEDULLA-UNIFIED-DATA-PLANE-R794.3")
@pytest.mark.parametrize("event", [SPARQL_UPDATE_EVENT, "sparql_update"])
def test_an_update_that_breaks_a_shape_names_the_rule_and_only_a_readable_node(
    clean_graph, event
):
    """The refusal has the code, the shape and the caller's node, and changes nothing.
    The same update over a row the caller may not read finds nothing to refuse."""
    import os
    import uuid

    from conftest import register_commons_agents, request_context

    from medulla.client import EngineResponseError, SyncMedullaClient

    # A core Tool with no classification breaks a shape every graph enforces.
    tool = "<https://knuckles-team.github.io/ontology/core#Tool>"
    seed = 'INSERT DATA { <http://ex/a> <http://ex/p> "kept-value" }'
    retype = f"INSERT {{ ?s a {tool} }} WHERE {{ ?s <http://ex/p> ?o }}"
    people = [f"sparql-{kind}-{uuid.uuid4().hex[:8]}" for kind in ("author", "other")]
    register_commons_agents(*people)
    author, other = (
        SyncMedullaClient.connect(
            socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
            verified_context=request_context(agent_id=person),
        )
        for person in people
    )
    try:
        _update(author, seed)
        assert author.nodes.compare_and_set(
            "<http://ex/a>", {}, {"_shared_scope": "private"}
        )
        with pytest.raises(EngineResponseError) as refused:
            author.apply_mutation(event, retype)
        text = str(refused.value)
        assert text.startswith("SHACL_VIOLATION"), text
        assert "ontology/core#" in text and "ConstraintComponent" in text, text
        assert "for node http://ex/a" in text and "kept-value" not in text, text
        assert "Tool" not in str(author.nodes.properties("<http://ex/a>"))
        assert other.apply_mutation(event, retype)["inserted"] == 0
    finally:
        author.close()
        other.close()


def _guarded_swap(new_value: str) -> str:
    """A release pointer swap guarded on the prior state (``"v1"``)."""
    return (
        'DELETE { <http://ex/release> <http://ex/current> "v1" } '
        f'INSERT {{ <http://ex/release> <http://ex/current> "{new_value}" }} '
        'WHERE { <http://ex/release> <http://ex/current> "v1" }'
    )


def _release_values(client) -> set[str]:
    rows = solution_values(
        client.rdf.sparql(
            "SELECT ?v WHERE { <http://ex/release> <http://ex/current> ?v }"
        )
    )
    return {row["v"] for row in rows}


# spec: MEDULLA-FEDERATED-QUERY-R749.2
@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R749")
@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R749.2")
def test_two_guarded_updates_on_one_prior_state_cannot_both_commit(clean_graph):
    """Two guarded swaps of one release pointer, released together at a barrier,
    commit exactly once: the loser is refused ``SPARQL_UPDATE_BASE_STALE`` when both
    were planned on the prior state, or finds its guard false and changes nothing
    when it planned after the winner. Never two winners, never none; a retry of the
    loser changes nothing."""
    import os
    import threading

    from conftest import request_context

    from medulla.client import SyncMedullaClient

    def attempt(value: str, barrier: threading.Barrier, outcomes: dict) -> None:
        client = SyncMedullaClient.connect(
            socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
            verified_context=request_context(),
        )
        try:
            barrier.wait(timeout=30)
            try:
                outcomes[value] = _update(client, _guarded_swap(value))
            except Exception as error:  # the refusal is the outcome under test
                outcomes[value] = error
        finally:
            client.close()

    stale_refusals = 0
    for _round in range(50):
        clean_graph.graph.clear()
        _update(
            clean_graph,
            'INSERT DATA { <http://ex/release> <http://ex/current> "v1" }',
        )
        barrier = threading.Barrier(2)
        outcomes: dict[str, object] = {}
        threads = [
            threading.Thread(target=attempt, args=(value, barrier, outcomes))
            for value in ("v2", "v3")
        ]
        for thread in threads:
            thread.start()
        for thread in threads:
            thread.join(timeout=60)
        assert set(outcomes) == {"v2", "v3"}, outcomes

        winners = [
            value
            for value, outcome in outcomes.items()
            if isinstance(outcome, dict) and outcome["inserted"] == 1
        ]
        assert len(winners) == 1, outcomes
        loser = "v3" if winners[0] == "v2" else "v2"
        refused = outcomes[loser]
        if isinstance(refused, dict):
            # Planned after the winner committed: the guard was false.
            assert refused["inserted"] == 0 and refused["deleted"] == 0, refused
        else:
            assert "SPARQL_UPDATE_BASE_STALE" in str(refused), refused
            stale_refusals += 1
        assert _release_values(clean_graph) == {winners[0]}

        retried = _update(clean_graph, _guarded_swap(loser))
        assert retried["inserted"] == 0 and retried["deleted"] == 0, retried
        assert _release_values(clean_graph) == {winners[0]}
    # The refusal path is the point of the row; across 50 releases it must have fired.
    assert stale_refusals > 0
