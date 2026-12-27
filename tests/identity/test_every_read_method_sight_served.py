"""Every read method withholds a marked row and the rows of another principal.

The methods come from the engine's own list of row reads. Each has a case here,
judged by the secret of the row, or stands under the reason why another case proves it
(MEDULLA-IDENTITY-R944, MEDULLA-IDENTITY-R023.3). A new read method without either is a
failure.
"""

from __future__ import annotations

import json
import re
import uuid
from collections.abc import Callable, Iterator
from pathlib import Path
from typing import Any

import pytest

from identity.row_sight_setup import (
    GRAPH,
    MARKING,
    OF_PRINCIPAL,
    VECTOR,
    RowSightSetup,
    _text,
    row_sight_setup,
)
from medulla.client import EngineResponseError, SyncMedullaClient

pytestmark = pytest.mark.spec("MEDULLA-IDENTITY-R944")

LISTS = (
    Path(__file__).resolve().parents[2]
    / "crates/medulla-server-auth/src/access/read_classification.rs"
)
#: The parameters of one read of a row, by its id and its label.
Params = Callable[[str, str], dict[str, Any]]


def _plan(label: str) -> dict[str, Any]:
    return {"ops": [{"Scan": {"label": label}}]}


#: The reads that give the content of a row to whom may read it.
CONTENT: dict[str, Params] = {
    "GetNodeProperties": lambda i, _: {"node_id": i},
    "GetNodePropertiesBatch": lambda i, _: {"node_ids": [i]},
    "GetNodesByLabel": lambda _, label: {"label": label, "after": None, "limit": 50},
    "GetNodes": lambda _i, _l: {},
    "ToMsgpack": lambda _i, _l: {},
    "GetRdf": lambda _i, _l: {},
    "UnionGetNodeProperties": lambda i, _: {"graphs": [GRAPH], "node_id": i},
    "UnionGetNodesByLabel": lambda _, label: {
        "graphs": [GRAPH],
        "label": label,
        "limit": 50,
    },
    # The id of a row is no IRI, so a query finds the row by the word every row holds.
    "Sparql": lambda i, _: {
        "query": f"SELECT ?p ?o WHERE {{ ?s ?k '{i.split('-', 1)[1]}' . ?s ?p ?o }}"
    },
}
#: The reads that answer with ids, relations or numbers: no case gives a holder the
#: content, and none may name the content to anybody else.
OTHER: dict[str, Params] = {
    "GetNeighbors": lambda i, _: {"node_id": i},
    "GetNeighborhood": lambda i, _: {
        "node_id": i,
        "depth": 1,
        "edge_types": [],
        "per_node_limit": 9,
        "total_limit": 9,
        "exclude": [],
        "cursor": None,
    },
    "GetSubgraph": lambda i, _: {"node_ids": [i]},
    "GetBlastRadius": lambda i, _: {"node_id": i, "max_depth": 2},
    "GetContextView": lambda i, _: {"agent_id": i, "max_tokens": 4000},
    "HasNode": lambda i, _: {"node_id": i},
    "SemanticSearch": lambda _i, _l: {"query_embedding": VECTOR, "n_results": 1000},
    "Uql": lambda _, label: {"text": f"MATCH (:{label})", "params": {}},
    "UnifiedQuery": lambda _, label: {"plan": _plan(label)},
    "ExplainPlan": lambda _, label: {"plan": _plan(label)},
    "ExplainPolicy": lambda _, label: {"plan": _plan(label)},
    "ExplainProvenance": lambda _, label: {"plan": _plan(label)},
    "ExplainProvenanceByIds": lambda i, _: {"ids": [i]},
    "ExplainBelief": lambda i, _: {"node_id": i, "disclosure_level": None},
    "ExplainEvidence": lambda i, _: {"node_id": i},
    "EpistemicStatus": lambda i, _: {"node_id": i},
    "WhatChanged": lambda _i, _l: {"tx_from": 0, "tx_to": 2**62},
}
#: The reads whose handler, by the engine's list, gets the copy of the graph made for
#: the request. The cases `GetNodeProperties`, `GetNodes` and `ToMsgpack` read the same
#: copy.
SAME_COPY = """
AtomContext ArchitectureModelExport ArchitectureView
AwaitWatermark BatchL2Normalize BestTrajectory BetweennessCentrality BundleExport
BusRoster CodeExplanationNotes CodeExplanationRead CodeHealthSweep
ColumnLineage CommunityDetectEphemeral CommunityDetection
ComputeSimilarityEdges ConnectedComponents ContextFacts DegreeCentrality
DegreeCentralityAll DesignArtifactRead DesignSkillSequenceRead Diagnose DiffAgainst
DiscountedReturn Discover DistributedCompute EdgeCount EmbeddingSpaceGet FinanceAccountProject
FinanceOrderLimitCheck FinanceOrderReceiptGet FinancePerformance FinanceReceiptList
FinanceRecordGet FindCycle FiredTriggers Fork GetEdgeProperties GetEdgePropertiesBatch
GetEdges GetEdgesPage GetPredecessors GetShortestPath GetSuccessors GraphColoring
GraphLearnPredictNary HasEdge HasNodesBatch InDegree ListMemorySnapshots
ListRegisteredServers ListTriggers LiveArtifactGet MatchOntologyTerms
MaterializationStatus MeetingSummaryGet MemoryExport MemoryRecall MineClassifyFit
MineTopology MiningPipelineCompare MiningPipelineEvaluate MinimumSpanningTree NodeBody
NodeCount NodeCountBySource NodeIds ObserveScreen OutDegree OwlExplain OwlReason
OwlReasonDistributed PageRank ParseFile ParseFiles ParticipantRead PersonalizedPageRank
ProcessConformance ProcessDocumentExport ProcessModelExport ProjectionRead
RankByProvenance ReadMemorySnapshot ReadSpan RegimeForecast RegimeSizingInput
ResolveCandidates ResolveConflict RunMetrics RunRules RunTraceExport SceneChildren
SchemaContext SelectWebPages ShaclValidate ShexValidate SourceCoverage SparqlVirtual
StaleMaterializations StandardsDrift StreamCommittedOffset StreamRead
StronglyConnectedComponents SummariesAtLevel SummaryChildren SupplyChainImpact
SynthesizeSearchTask TopologicalSort GetNeighborsBatch UnionGetNeighbors
Vf2SubgraphMatch ViewportQuery ResolveViewportSelection WalletKeyTrustGet WorldTransform
""".split()
#: The reads that judge each row by `GraphReadAuthority::row_readable` or
#: `can_see_node`: a row without its content is no hit. `tests/test_row_sight_guard.py`
#: holds that rule in one place.
JUDGED_BY_ROW = """
ActionList ApprovalGateResolve ConfigLayers ConnectorRunGet ConnectorRuns
CrossSourceQuestion DataPrepDeclarationRead DeliveryList DeliveryStatus DeployRecordGet
DeployRecordList EdgeSearch ExplainFact GetDefect GoalIterations GoalList
IncidentEvidence IncidentRelatedClaims LifecycleTrace ListGraphs ProjectModeGet
ProposalList QuarantineRead SchemaDriftGet SchemaDriftList SourceConnectionGet
SourceConnectionList SourceMappingGet SpecQuestion SpecStatus StoredQueryGet
StoredQueryList TranscriptRead BookmarkRelations BookmarkSemanticSearch
MeetingTranscriptRead
""".split()
#: The reads that run a plan or a ranking over the view `Uql` and `SemanticSearch`
#: read, where a row without its content is no candidate.
SAME_VIEW = """
EncodedDocumentSearch IndexlessRetrieve KnowledgeStream NlQuery
NlQueryExplain NlQueryPlan ReadContinuousQuery RetrievalContextSearch RetrievalRound
TxnUnifiedQuery TxnUql
""".split()
# : The reads that search or walk many rows, by the word their rows share. Each answers
# the : secret of a row to whom may read it.
RETRIEVALS: dict[str, Callable[[str], dict[str, Any]]] = {
    "ArgumentMapGet": lambda w: {"map_id": w},
    "ArgumentMapEvaluate": lambda w: {
        "map_id": w,
        "semantics": "grounded",
        "node_budget": None,
    },
    "CatalogRead": lambda w: {
        "op": {"op": "search", "text": w, "kinds": ["CatalogGlossaryTerm"]}
    },
    "CodeContext": lambda w: {"request": {"anchor": f"callee_{w}", "question": "how"}},
    "CodeNavigation": lambda w: {
        "request": {"action": "instances", "symbol": f"callee_{w}"}
    },
    "ContextCompile": lambda w: {
        "request": {
            "query_text": w,
            "query_embedding": [],
            "budget": {
                "window_tokens": 400,
                "reserved_output_tokens": 0,
                "caller_ceiling_tokens": None,
                "money_ceiling_micro": None,
                "price_micro_per_token": None,
                "latency_ceiling_ms": None,
                "tokens_per_second": None,
            },
            "tokenizer_id": "bytes-estimate",
            "tokenizer_version": "1",
            "mode": "lexical",
            "top_n": 16,
        }
    },
    "CorpusRetrieve": lambda w: {"request": {"mode": "grep", "pattern": w}},
}
ELSEWHERE: dict[str, str] = {
    **dict.fromkeys(SAME_COPY, "reads the copy made for the request"),
    **dict.fromkeys(JUDGED_BY_ROW, "judges every row by the one rule"),
    **dict.fromkeys(SAME_VIEW, "ranks or plans over the narrowed view"),
    **dict.fromkeys(RETRIEVALS, "test_a_retrieval_tells_nothing_of_a_closed_row"),
    "GetMatView": "refused while row rules are on",
    "PlanMatViewGet": "refused for a request that lacks a marking of the graph",
    "CdcRead": "tests/identity/test_row_sight_served.py reads the feeds",
    "Watch": "tests/identity/test_row_sight_served.py reads the feeds",
    "OpenGraphSnapshot": "tests/identity/test_row_sight_served.py reads the feeds",
    "ReadGraphChanges": "tests/identity/test_row_sight_served.py reads the feeds",
}


def _row_reads() -> set[str]:
    source = LISTS.read_text(encoding="utf-8")
    listed = source.split("const RLS_ROUTED: &[&str] = &[", 1)[1].split("\n];", 1)[0]
    return set(re.findall(r'^    "(\w+)",', listed, re.MULTILINE))


def test_every_read_of_rows_has_a_case_or_a_reason() -> None:
    """A read method that is in no list here is new and needs a case."""
    listed = [*CONTENT, *OTHER, *ELSEWHERE]
    assert len(listed) == len(set(listed)), "a method stands in two lists"
    named, reads = set(listed), _row_reads()
    assert len(reads) > 150, "the list of the engine was not read"
    assert reads - named == set(), "without a case or a reason"
    assert named - reads == set(), "no read of rows any more"


def _as_statement(setup: RowSightSetup, kind: str) -> str:
    """Store a second row of the kind whose secret is an RDF statement; its id.

    `GetRdf` answers statements only: a row under an IRI, a value with its datatype."""
    keeper = {"own": setup.reader, "foreign": setup.system, "unit": setup.principal}
    client = keeper.get(kind, setup.author)
    # The author of a source record is no reader of it.
    readers = (client, setup.system)
    row = next(filter(None, (c.nodes.properties(setup.ids[kind]) for c in readers)))
    if kind != "foreign":
        row = {k: v for k, v in row.items() if k not in ("_owner_id", "tenant")}
    del row["tx_from"]
    node = f"<urn:row-sight:{setup.ids[kind]}>"
    cell = {
        "value": setup.secrets[kind],
        "datatype": "http://www.w3.org/2001/XMLSchema#string",
    }
    client.nodes.add(node, {**row, "urn:row-sight:secret": cell})
    return node


@pytest.fixture(scope="module")
def rows() -> Iterator[RowSightSetup]:
    with row_sight_setup() as setup:
        # A preference takes no statement: its fields are a closed list.
        kinds = [kind for kind in setup.ids if kind != "preference"]
        statements = [_as_statement(setup, kind) for kind in kinds]
        try:
            yield setup
        finally:
            for node in statements:
                setup.system.nodes.remove(node)


def _told(
    client: SyncMedullaClient, rows: RowSightSetup, method: str, kind: str = "marked"
) -> set[str]:
    label = OF_PRINCIPAL.get(kind, rows.label)
    params = {**CONTENT, **OTHER}[method](rows.ids[kind], label)
    try:
        answer = client._send(method, params, GRAPH)
    except EngineResponseError as refused:
        answer = str(refused)
        assert "INTERNAL" not in answer, answer
    return rows.told(answer)


@pytest.mark.parametrize("method", [*CONTENT, *OTHER])
def test_a_read_method_withholds_the_content(rows: RowSightSetup, method: str) -> None:
    """The marked row and the rows of others tell nothing to a plain reader."""
    unreadable = {"marked", "private", "named", "sourced", "foreign", *OF_PRINCIPAL}
    assert _told(rows.reader, rows, method) & unreadable == set()
    if method in CONTENT:
        assert "marked" in _told(rows.holder, rows, method)


@pytest.mark.spec("MEDULLA-IDENTITY-R023.3")
@pytest.mark.parametrize("kind", list(OF_PRINCIPAL))
@pytest.mark.parametrize("method", [*CONTENT, *OTHER])
def test_a_read_method_keeps_the_rows_of_another_principal(
    rows: RowSightSetup, method: str, kind: str
) -> None:
    """One agent carries both; asked for the row itself, the reader is told nothing."""
    assert _told(rows.reader, rows, method, kind) & set(OF_PRINCIPAL) == set()
    if method in CONTENT and (method, kind) != ("GetRdf", "preference"):
        assert kind in _told(rows.principal, rows, method, kind)


def _retrieved_rows(word: str, secret: str) -> dict[str, dict[str, Any]]:
    """One row, or two linked ones, for each retrieval; the secret stands in all."""
    term = {
        "scheme": "urn:scheme:sight",
        "pref_label": f"{word} {secret}",
        "definition": "A term with a secret name.",
        "status": "approved",
    }
    nodes = [{"nodeID": secret, "type": "I", "text": secret}]
    symbol = {"type": "Function", "symbol_type": "function", "line": 1}
    return {
        f"argument_map:{word}": {
            "type": "ArgumentMap",
            "map_id": word,
            "json": json.dumps({"nodes": nodes, "edges": []}),
        },
        f"term-{word}": {
            "type": "https://knuckles-team.github.io/ontology/catalog#CatalogGlossaryTerm",
            "record": json.dumps(term),
        },
        f"callee-{word}": {**symbol, "qualified_name": f"callee_{word}"},
        f"caller-{word}": {**symbol, "qualified_name": f"caller_{secret}"},
        f"document-{word}": {"type": "Document", "name": f"{word} {secret}"},
    }


@pytest.mark.parametrize(
    "closed",
    [
        {"_shared_scope": "private"},
        {"_shared_scope": "org", "_markings": [MARKING]},
        {
            "_shared_scope": "org",
            "source_access_public": False,
            "source_access_read_roles": ["nobody"],
        },
    ],
    ids=["private", "marked", "sourced"],
)
def test_a_retrieval_tells_nothing_of_a_closed_row(
    rows: RowSightSetup, closed: dict[str, Any]
) -> None:
    """An answer made from many rows holds only what its caller may read of each."""
    word, secret = f"r{uuid.uuid4().hex}", f"secret-{uuid.uuid4().hex}"
    stored = _retrieved_rows(word, secret)
    # The System identity holds the marking and reads every row.
    keeper, link = rows.system, {"relationship": "calls"}

    def told(client: SyncMedullaClient) -> set[str]:
        found = set()
        for method, params in RETRIEVALS.items():
            try:
                answer = client._send(method, params(word), GRAPH)
            except EngineResponseError as refused:
                answer = str(refused)
                assert "INTERNAL" not in answer, (method, answer)
            # The glossary answers with the name, and a compiled bundle with the id.
            if secret in _text(answer) or f"document-{word}" in _text(answer):
                found.add(method)
        return found

    try:
        for node, row in stored.items():
            # Only the review writes a term, or the System identity in its place.
            writes = keeper if node == f"term-{word}" else rows.author
            owned = {"_owner_id": f"usr:a-{rows.word}"}
            writes.nodes.add(node, {**row, **closed, **owned})
        keeper.edges.add(f"caller-{word}", f"callee-{word}", link)
        assert told(rows.reader) == set()
        assert told(keeper) == set(RETRIEVALS)
        for node in stored:
            absent = f"never-{uuid.uuid4().hex}"
            hidden, unknown = (
                str(rows.reader._send("EpistemicStatus", {"node_id": n}, GRAPH))
                for n in (node, absent)
            )
            if "_markings" not in closed:
                assert hidden.replace(node, absent) == unknown
        changed = _text(
            rows.reader._send("WhatChanged", {"tx_from": 0, "tx_to": 2**62}, GRAPH)
        )
        assert secret not in changed
        assert "_markings" in closed or not any(node in changed for node in stored)
    finally:
        for node in stored:
            keeper.nodes.remove(node)


@pytest.mark.spec("MEDULLA-IDENTITY-R023.4")
@pytest.mark.parametrize("kind", list(OF_PRINCIPAL))
def test_a_row_of_another_principal_answers_as_an_absent_one(
    rows: RowSightSetup, kind: str
) -> None:
    """A read by id does not tell a kept row from one that was never written."""

    def ask(node: str) -> Any:
        return rows.reader._send("GetNodeProperties", {"node_id": node}, GRAPH)

    assert ask(rows.ids[kind]) == ask(f"never-{rows.word}")
    assert not rows.reader.nodes.has(rows.ids[kind])


FILTERS: dict[str, Callable[[SyncMedullaClient, str, str], Any]] = {
    "sql": lambda c, label, value: c.query.sql(
        f"SELECT count(*) AS n FROM nodes WHERE type = '{label}'"
        f" AND secret = '{value}'"  # sanitizer:ignore
    ),
    "cypher": lambda c, label, value: c.query.cypher_read(
        f"MATCH (n:{label}) WHERE n.secret = '{value}' RETURN n.id AS id"
    ),
    "uql": lambda c, label, value: c.query.uql(
        f"MATCH (:{label}) WHERE secret = '{value}'"
    ),
    "sparql": lambda c, _, value: c.rdf.sparql(
        f"SELECT (COUNT(?s) AS ?n) WHERE {{ ?s ?p '{value}' }}"
    ),
    "text": lambda c, _, value: c.query.uql(f"MATCH () |> TEXT '{value}' |> LIMIT 9"),
}


@pytest.mark.parametrize("way", list(FILTERS))
def test_a_filter_on_a_withheld_value_answers_like_one_on_no_value(
    rows: RowSightSetup, way: str
) -> None:
    """The right value and a wrong one get the same answer, so nobody can guess."""
    right, wrong = rows.secrets["marked"], "secret-" + "0" * 32

    def ask(client: SyncMedullaClient, value: str) -> str:
        return re.sub(
            r"secret-\w{32}", "", str(FILTERS[way](client, rows.label, value))
        )

    assert ask(rows.reader, right) == ask(rows.reader, wrong)


def _markings(client: SyncMedullaClient, node: str) -> Any:
    return client.nodes.properties(node).get("_markings")


def test_no_write_takes_a_marking_off_a_row() -> None:
    """A row keeps its markings through a replacement; naming others is refused."""
    with row_sight_setup() as rows:
        node, (marking,) = (
            rows.ids["marked"],
            _markings(rows.holder, rows.ids["marked"]),
        )
        rows.author.nodes.add(node, {"type": rows.label, "word": "again"})
        kept = rows.author.nodes.properties(node)
        assert (kept["_markings"], kept["word"]) == ([marking], "again")
        for value in ([], None, ["other"]):
            for writer in (rows.author, rows.system):
                with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
                    writer.nodes.add(
                        node, {"type": rows.label, "word": "off", "_markings": value}
                    )
        assert rows.author.nodes.properties(node)["word"] == "again"


def test_who_may_delete_a_row_writes_it_again_without_the_marking() -> None:
    """The way the refusal names; somebody without the marking cannot go it."""
    with row_sight_setup() as rows:
        node = rows.ids["marked"]
        with pytest.raises(EngineResponseError):
            rows.reader.nodes.remove(node)
        assert _markings(rows.author, node) == [MARKING]
        rows.author.nodes.remove(node)
        rows.author.nodes.add(
            node, {"type": rows.label, "word": "open", "_shared_scope": "org"}
        )
        assert rows.reader.nodes.properties(node)["word"] == "open"


@pytest.mark.parametrize("stored", [True, False], ids=["stored", "new"])
def test_a_marking_nobody_registered_is_refused(stored: bool) -> None:
    """It would close the row to its owner too; the refusal says where to go."""
    with row_sight_setup() as rows:
        node = rows.ids["shared"] if stored else f"new-{rows.word}"
        for value, reason in (
            (["mistyped"], "marking:mistyped"),
            (None, "list"),
            ("pii", "list|keeps its markings"),
        ):
            with pytest.raises(EngineResponseError, match=reason):
                rows.author.nodes.add(node, {"type": rows.label, "_markings": value})
        assert rows.system.nodes.has(node) is stored
        if stored:
            assert "_markings" not in rows.author.nodes.properties(node)


def test_only_its_owner_marks_a_stored_row() -> None:
    """An owner makes its row more confidential; anybody else is told of the claim."""
    with row_sight_setup() as rows:
        node = rows.ids["shared"]
        marked = {"type": rows.label, "_markings": [MARKING]}
        with pytest.raises(EngineResponseError, match="shared with you for reading"):
            rows.reader.nodes.add(node, marked)
        # Who may change the row marks it no more than who only reads it.
        rows.author.nodes.compare_and_set(node, {}, {"_grant_rights": {"*": "write"}})
        for other in (rows.reader, rows.system):
            with pytest.raises(EngineResponseError, match="ClassificationClaim"):
                other.nodes.add(node, {"type": rows.label, "_markings": [MARKING]})
        assert "_markings" not in rows.author.nodes.properties(node)
        rows.author.nodes.add(node, {"type": rows.label, "_markings": [MARKING]})
        assert _markings(rows.author, node) == [MARKING]
        assert _markings(rows.reader, node) is None
