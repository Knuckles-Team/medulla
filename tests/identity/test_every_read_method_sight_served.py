"""Every read method withholds a marked row and the rows of another principal.

The methods come from the engine's own list of row reads. Each has a case here,
judged by the secret of the row, or stands under the reason why another case proves it
(MEDULLA-IDENTITY-R944, MEDULLA-IDENTITY-R023.3). A new read method without either is a
failure.
"""

from __future__ import annotations

import re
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
    "Sparql": lambda i, _: {"query": f"SELECT ?p ?o WHERE {{ <{i}> ?p ?o }}"},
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
AtomContext ArchitectureModelExport ArchitectureView ArgumentMapEvaluate ArgumentMapGet
AwaitWatermark BatchL2Normalize BestTrajectory BetweennessCentrality BundleExport
BusRoster CodeContext CodeExplanationNotes CodeExplanationRead CodeHealthSweep
CodeNavigation ColumnLineage CommunityDetectEphemeral CommunityDetection
ComputeSimilarityEdges ConnectedComponents ContextFacts CorpusRetrieve DegreeCentrality
DegreeCentralityAll DesignArtifactRead DesignSkillSequenceRead Diagnose DiffAgainst
DiscountedReturn Discover DistributedCompute EdgeCount FinanceAccountProject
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
ActionList ApprovalGateResolve CatalogRead ConfigLayers ConnectorRunGet ConnectorRuns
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
ContextCompile EncodedDocumentSearch IndexlessRetrieve KnowledgeStream NlQuery
NlQueryExplain NlQueryPlan ReadContinuousQuery RetrievalContextSearch RetrievalRound
TxnUnifiedQuery TxnUql
""".split()
ELSEWHERE: dict[str, str] = {
    **dict.fromkeys(SAME_COPY, "reads the copy made for the request"),
    **dict.fromkeys(JUDGED_BY_ROW, "judges every row by the one rule"),
    **dict.fromkeys(SAME_VIEW, "ranks or plans over the narrowed view"),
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


@pytest.fixture(scope="module")
def rows() -> Iterator[RowSightSetup]:
    with row_sight_setup() as setup:
        yield setup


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
    if method in CONTENT:
        assert kind in _told(rows.principal, rows, method, kind)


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
        f"SELECT count(*) AS n FROM nodes WHERE type = '{label}' AND secret = '{value}'"
    ),
    "cypher": lambda c, label, value: c.query.cypher_read(
        f"MATCH (n:{label}) WHERE n.secret = '{value}' RETURN n.id AS id"
    ),
    "uql": lambda c, label, value: c.query.uql(
        f"MATCH (n:{label}) WHERE n.secret = '{value}'"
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
        for other in (rows.reader, rows.system):
            with pytest.raises(EngineResponseError, match="ClassificationClaim"):
                other.nodes.add(node, {"type": rows.label, "_markings": [MARKING]})
        assert "_markings" not in rows.author.nodes.properties(node)
        rows.author.nodes.add(node, {"type": rows.label, "_markings": [MARKING]})
        assert _markings(rows.author, node) == [MARKING]
        assert _markings(rows.reader, node) is None
