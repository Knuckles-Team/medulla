"""Every text a request brings is bounded, and the server goes on serving.

The first test reads the request models: a new field that holds a text is not in
the lists below, and the test fails until somebody says what reads it.
"""

from __future__ import annotations

import ast
import os
import re
import time
from collections.abc import Callable, Iterator
from pathlib import Path

import pytest
from conftest import (
    register_commons_agents,
    request_context,
)

from medulla.client import SyncMedullaClient

ROOT = Path(__file__).resolve().parents[1]
NAMED = re.compile(
    r"(^|_)(query|text|sparql|turtle|ttl|shapes?|rules?|ontology|mapping|expr|expression"
    r"|schema_?|trig|nquads|ntriples|documents?|cypher|uql|sql|formula|filter|condition"
    r"|definition|statement|pattern|regex|script|xml|content|predicate)$"
)
COMPLEX = "QUERY_TOO_COMPLEX"
READER = "agent-query-limits"


def around(depth: int, inner: str, left: str = "(", right: str = ")") -> str:
    return left * depth + inner + right * depth


def uql(depth: int) -> Iterator[str]:
    yield f"MATCH () |> WHERE {around(depth, 'a = 1')}"
    yield f"MATCH () |> WHERE {'NOT ' * depth}a = 1"


def sql(depth: int) -> Iterator[str]:
    yield f"SELECT {around(depth, '1')}"
    yield f"SELECT * FROM {around(depth, 'SELECT 1 AS a', '(', ') AS t')}"


def sparql(depth: int) -> Iterator[str]:
    yield f"SELECT ?s WHERE {{ ?s ?p ?o FILTER({around(depth, '?o = 1')}) }}"
    yield f"SELECT ?s WHERE {around(depth, '?s ?p ?o', '{', '}')}"
    yield f"SELECT ?s WHERE {{ ?s {around(depth, '<urn:p>')}+ ?o }}"


def construct(depth: int) -> Iterator[str]:
    inside = around(depth, "?s ?p ?o", "{", "}")
    yield f"CONSTRUCT {{ ?s ?p ?o }} WHERE {inside}"


def graphql(depth: int) -> Iterator[str]:
    yield around(depth, "a", "{ a ", "}")
    yield f"{{ a(x: {around(depth, '1', '[', ']')}) }}"


def cypher(depth: int) -> Iterator[str]:
    yield f"MATCH (n) WHERE {around(depth, 'n.a = 1')} RETURN n.id AS id"


def turtle(depth: int) -> Iterator[str]:
    yield f"<urn:a> <urn:p> {around(depth, '1', '[ <urn:p> ', ' ]')} ."
    yield f"<urn:a> <urn:p> {around(depth, '')} ."
    yield f"<urn:a> <urn:p> {around(depth, '1', '<<( <urn:a> <urn:p> ', ' )>>')} ."


def owl(depth: int) -> Iterator[str]:
    """A class expression that is nested by its statements."""
    prefixes = (
        "@prefix owl: <http://www.w3.org/2002/07/owl#> .\n"
        "@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .\n"
    )
    steps = "".join(
        f"<urn:c{n}> owl:complementOf <urn:c{n + 1}> .\n" for n in range(depth)
    )
    yield f"{prefixes}<urn:a> rdfs:subClassOf <urn:c0> .\n{steps}"


def shex(depth: int) -> Iterator[str]:
    inner = '{"type": "NodeConstraint", "nodeKind": "iri", "id": "urn:S"}'
    nested = around(depth, inner, '{"type": "ShapeNot", "shapeExpr": ', "}")
    yield f'{{"type": "Schema", "shapes": [{nested}]}}'


def rules(depth: int) -> Iterator[str]:
    yield f"p(?x) :- {around(depth, 'q(?x)')} ."


def words(depth: int) -> Iterator[str]:
    yield around(depth, "a")


#: How a language refuses a text that nests too deep. `None`: its reader does not go one
#: level deeper for each bracket, so the text is answered or refused for what it says.
LANGUAGES: dict[str, tuple[Callable[[int], Iterator[str]], str | None]] = {
    "uql": (uql, "deeper than"),
    "sql": (sql, COMPLEX),
    "sparql": (sparql, COMPLEX),
    "construct": (construct, COMPLEX),
    "graphql": (graphql, COMPLEX),
    "cypher": (cypher, COMPLEX),
    "shex": (shex, "recursion limit"),
    "owl": (owl, COMPLEX),
    "chain": (owl, None),
    "turtle": (turtle, None),
    "rules": (rules, None),
    "words": (words, None),
}

Sender = Callable[[SyncMedullaClient, str], object]


def method(name: str, field: str, **more: object) -> Sender:
    return lambda client, text: client._send(name, {**more, field: text})


def plan(op: str, field: str, **more: object) -> Sender:
    def send(client: SyncMedullaClient, text: str) -> object:
        ops = [{"Scan": {"label": "Deep"}}, {op: {**more, field: text}}]
        if op != "Reason":
            return client._send("UnifiedQuery", {"plan": {"ops": ops}})
        # Reasoning runs as a job: its end is the answer.
        asked = {"plan": {"ops": ops}, "latency_class": "analytical"}
        job = client._send("UnifiedQuery", asked)["job_id"]
        deadline = time.monotonic() + 30
        ended = ("Succeeded", "Failed", "Cancelled")
        while not any(state in client.jobs.status(job)["state"] for state in ended):
            assert time.monotonic() < deadline, client.jobs.status(job)
            time.sleep(0.05)
        return None

    return send


def in_transaction(name: str, field: str, **more: object) -> Sender:
    def send(client: SyncMedullaClient, text: str) -> object:
        begun = client._send("BeginTxn", {"graph": None, "isolation": None})
        txn = begun["txn_id"] if isinstance(begun, dict) else begun
        try:
            return client._send(name, {**more, "txn_id": txn, field: text})
        finally:
            client._send("Rollback", {"txn_id": txn})

    return send


def stored(language: str) -> Sender:
    def send(client: SyncMedullaClient, text: str) -> object:
        query = {
            "name": f"deep-{language}",
            "version": 1,
            "language": language,
            "text": text,
            "params": {},
            "materialize": False,
            "refresh": {"kind": "on_change"},
        }
        return client._send("StoredQueryPut", {"query": query})

    return send


def corrected(client: SyncMedullaClient, text: str) -> object:
    asked = {"text": "all", "rejected_uql": "MATCH ()", "approved_uql": text}
    return client._send("NlQueryCorrect", asked)


NO_ROWS: dict[str, object] = {"tables": []}
MAPPING = """@prefix rr: <http://www.w3.org/ns/r2rml#> .
<urn:map> rr:logicalTable [ rr:tableName "t" ] ;
  rr:subjectMap [ rr:template "urn:row:{id}" ] ;
  rr:predicateObjectMap [ rr:predicate <urn:p> ; rr:objectMap [ rr:column "v" ] ] .
"""
#: Every field that a reader of a language gets, and the request that brings it there.
SENT: dict[str, tuple[str, Sender]] = {
    "MethodUqlParams.text": ("uql", method("Uql", "text")),
    "MethodTxnUqlParams.text": ("uql", in_transaction("TxnUql", "text")),
    "MethodSqlParams.query": ("sql", method("Sql", "query")),
    "MethodSparqlParams.query": ("sparql", method("Sparql", "query")),
    "MethodSparqlVirtualParams.query": (
        "sparql",
        method("SparqlVirtual", "query", mapping=MAPPING, **NO_ROWS),
    ),
    "MethodSparqlVirtualParams.mapping": (
        "turtle",
        method("SparqlVirtual", "mapping", query="ASK {}", **NO_ROWS),
    ),
    "MethodGraphQlParams.query": (
        "graphql",
        method("GraphQl", "query", variables=None),
    ),
    "MethodCypherQueryParams.query": (
        "cypher",
        method("CypherQuery", "query", mode="read"),
    ),
    "MethodTxnConstructParams.sparql": (
        "construct",
        in_transaction("TxnConstruct", "sparql", graph=None),
    ),
    "MethodTxnAxiomParams.turtle": ("turtle", in_transaction("TxnAxiom", "turtle")),
    "StoredQuery.text uql": ("uql", stored("uql")),
    "StoredQuery.text sql": ("sql", stored("sql")),
    "StoredQuery.text sparql": ("sparql", stored("sparql")),
    "OpSparqlBgpBody.query": ("sparql", plan("SparqlBgp", "query", var="s")),
    "OpReasonBody.ontology": (
        "chain",
        plan("Reason", "ontology", target_class="urn:a"),
    ),
    "OpValidateShapeBody.shapes": (
        "turtle",
        plan("ValidateShape", "shapes", keep="conforming", shape="urn:S"),
    ),
    "MethodNlQueryCorrectParams.approved_uql": ("uql", corrected),
    "MethodOwlReasonParams.ontology": (
        "owl",
        method("OwlReason", "ontology", min_confidence=0.0),
    ),
    "MethodOwlExplainParams.ontology": (
        "owl",
        method("OwlExplain", "ontology", sub="urn:a", sup="urn:c0"),
    ),
    "MethodOwlReasonDistributedParams.ontology": (
        "owl",
        method("OwlReasonDistributed", "ontology", graphs=[], min_confidence=0.0),
    ),
    "MethodOntologyCanonicalHashParams.turtle": (
        "turtle",
        method("OntologyCanonicalHash", "turtle"),
    ),
    "MethodOntologyInspectParams.documents": (
        "turtle",
        lambda client, text: client._send("OntologyInspect", {"documents": [text]}),
    ),
    "MethodAddTriplesParams.turtle": ("turtle", method("AddTriples", "turtle")),
    "MethodAddTriplesParams.trig": ("turtle", method("AddTriples", "trig")),
    "MethodRemoveTriplesParams.turtle": ("turtle", method("RemoveTriples", "turtle")),
    "MethodShaclValidateParams.shapes": ("turtle", method("ShaclValidate", "shapes")),
    "MethodIcvConfigureParams.shapes": (
        "turtle",
        method("IcvConfigure", "shapes", mode="warn"),
    ),
    "MethodShexValidateParams.schema_": (
        "shex",
        method("ShexValidate", "schema", shape_map=[]),
    ),
    "MethodRunRulesParams.rules": (
        "rules",
        lambda client, text: client._send("RunRules", {"rules": [text]}),
    ),
    "MethodRunRulesParams.ontology_ttl": ("chain", method("RunRules", "ontology_ttl")),
    "MethodRunTemporalRulesParams.text": ("rules", method("RunTemporalRules", "text")),
    "MethodTsDefineSeriesParams.expr": (
        "words",
        method("TsDefineSeries", "expr", series_id="deep", source="none"),
    ),
    "MethodNlQueryParams.text": ("words", method("NlQuery", "text")),
    "MethodNlQueryPlanParams.text": ("words", method("NlQueryPlan", "text")),
    "MethodNlQueryExplainParams.text": ("words", method("NlQueryExplain", "text")),
}

#: Read by the reader named, which a request of `SENT` reaches as well.
SAME_READER = {
    "AnalyticalQuerySparqlBody.query": "sparql",
    "ColumnLineageOpDeriveFromSql.sql": "sql",
    "CompetencyQuestion.sparql": "sparql",
    "DocumentSetKindSavedQuery.saved_query": "uql",
    "ForeignSourceSpecCypherBody.query": "cypher",
    "ForeignSourceSpecRemoteEngineBody.cypher": "cypher",
    "ForeignSourceSpecRemoteEngineBody.uql": "uql",
    "ForeignSourceSpecSqlBody.query": "sql",
    "ForeignSourceSpecTrinoBody.query": "sql",
    "KnowledgeStreamQueryRdf.query": "sparql",
    "KnowledgeStreamQuerySql.query": "sql",
    "LineageEvent.sql_text": "sql",
    "MethodRegisterGraphViewParams.mapping": "turtle",
    "QualityRule.expression": "sql",
    "QuerySource.text": "uql",
    "SourceQueryRequest.sql": "sql",
}

#: Words, names and records: nothing reads them as a language that nests. An XML
#: document has the depth of its own setting.
PLAIN = frozenset(
    """
    AccelerationPolicy.hot_subset_predicate
    AgentPart.text
    AifNode.text
    BookmarkSemanticSearchRequest.query_text
    CatalogReadOpSearch.text
    CheckpointContent.content
    ClaimPerspective.statement
    CodeMapQuery.behavior_text
    CompetencyQuestion.text
    ContextBundleRequest.query_text
    ContextSection.text
    CorpusRequest.pattern
    DashboardPanel.query
    DataContract.quality_rules
    DeclaredText.text
    DecomposeSubtask.answer_schema
    DecomposeSubtask.text
    DescriptionProposal.text
    EvaluateRuleOp.rule
    EvaluateRuleOp.text
    ExplainFactRequest.predicate
    FeedItem.text
    FileDefectRequest.text
    ForeignSourceSpecBrainGuardedBody.query
    ForeignSourceSpecMetastoreBody.database_filter
    ForeignSourceSpecTrinoBody.schema_
    GapUpsertRequest.statement
    GlossaryTerm.definition
    Goal.statement
    GraphReference.query
    HierarchyPart.query
    HorizonCheckpoint.rule
    JustifyClaimContentTheorem.theorem_statement
    KnowledgeStreamQueryCrossModal.text
    LineageCatalogTable.schema_
    LoadSetQuestion.job_text
    MarkdownSource.text
    MemoryRecord.text
    MethodAddTriplesParams.nquads
    MethodAddTriplesParams.ntriples
    MethodApplyMultisigMutationParams.query
    MethodApplyMutationParams.query
    MethodArchitectureModelImportParams.document
    MethodAtomContextParams.query
    MethodDiscoverParams.query_text
    MethodEncodeDocumentParams.text
    MethodMatchOntologyTermsParams.query
    MethodNlQueryCorrectParams.rejected_uql
    MethodNlQueryCorrectParams.text
    MethodProcessDocumentImportParams.document
    MethodRemoveTriplesParams.ntriples
    MethodRunRulesParams.query_predicate
    MethodSchemaContextParams.schema_
    OntologySliceRequest.unit_text
    OpRankEmbedBody.text
    OpRankTextBody.query
    OpValidateShapeBody.shape
    PerspectiveQuery.text
    PlanItem.text
    ProgramPhrasing.text
    Proposal.statement
    QueryResult.answer_text
    RdfTriple.predicate
    RelationshipTypeMapping.join_condition
    ResolutionMerged.content
    RetrievalArbitrationClaim.text
    RetrievalContextSearchRequest.query
    RetrievalCritique.text
    RetrievalFeedback.original_query
    SampleUnit.text
    SelectWebPagesRequest.query
    SelectionPart.query
    SemanticSearchProbeCanonicalText.text
    SessionNoteBody.content
    SkillSubtask.text
    SnapshotClaim.text
    SourceMappingOpPropose.mapping
    SqlDump.sql
    StatePart.query
    StatisticalInputs.classification_rules
    SummaryClaim.text
    SummarySegmentText.text
    SummarySpan.text
    SymbolEditOp.new_text
    SyncActionSubmit.content
    TaskContext.row_text
    ToolAssignmentRequest.task_text
    WorkflowMatch.text
    WorkflowQuery.text
    """.split()
)


def named_texts() -> set[str]:
    """Every field of a request whose name says it may hold a text to be read."""
    tree = ast.parse((ROOT / "medulla/generated/models.py").read_text())
    fields: dict[str, dict[str, str]] = {}
    aliases: dict[str, str] = {}
    for node in tree.body:
        if isinstance(node, ast.ClassDef):
            fields[node.name] = {
                item.target.id: ast.unparse(item.annotation)
                for item in node.body
                if isinstance(item, ast.AnnAssign) and isinstance(item.target, ast.Name)
            }
        elif isinstance(node, ast.Assign) and isinstance(node.targets[0], ast.Name):
            aliases[node.targets[0].id] = ast.unparse(node.value)
    found: set[str] = set()
    seen: set[str] = set()
    open_types = [n for n in fields if n.startswith("Method") and n.endswith("Params")]
    while open_types:
        name = open_types.pop()
        if name in seen:
            continue
        seen.add(name)
        for field, kind in fields.get(name, {"": aliases.get(name, "")}).items():
            open_types += [
                word
                for word in re.findall(r"\w+", kind)
                if word in fields or word in aliases
            ]
            if (
                NAMED.search(field)
                and re.search(r"\bstr\b", kind)
                and "Literal" not in kind
            ):
                found.add(f"{name}.{field}")
    return found


def test_every_text_of_a_request_says_what_reads_it() -> None:
    known = {key.split(" ")[0] for key in SENT} | set(SAME_READER) | PLAIN
    assert named_texts() - known == set(), "say what reads the new field"
    assert set(SAME_READER.values()) <= set(LANGUAGES)


def said(send: Sender, client: SyncMedullaClient, text: str) -> str:
    """What the server answers to `text`; the connection must hold."""
    try:
        send(client, text)
    except (ConnectionError, OSError, TimeoutError):
        raise
    except Exception as refused:
        return f"{type(refused).__name__} {refused}"
    return ""


# spec: MEDULLA-FEDERATED-QUERY-R769.2
@pytest.mark.parametrize("field", sorted(SENT))
def test_every_request_with_a_text_is_bounded(
    clean_graph: SyncMedullaClient, field: str
) -> None:
    """A text nested 300 or 20,000 deep is refused by name, and the server lives on."""
    clean_graph.nodes.add("deep-1", {"type": "Deep", "a": 1})
    language, send = SENT[field]
    texts, refusal = LANGUAGES[language]
    for depth in (300, 20_000):
        for text in texts(depth):
            answer = said(send, clean_graph, text)
            if refusal is not None and "must hold 1 to" not in answer:
                assert refusal in answer, (depth, text[:60], answer[:300])
    assert clean_graph.nodes.has("deep-1")


# spec: MEDULLA-FEDERATED-QUERY-R769.2
def test_a_caller_who_may_only_read_does_not_end_the_server(
    clean_graph: SyncMedullaClient,
) -> None:
    socket_path = os.environ["GRAPH_SERVICE_SOCKET"]
    clean_graph.nodes.add("deep-1", {"type": "Deep", "a": 1})
    register_commons_agents(READER, socket_path=socket_path)
    context = request_context(agent_id=READER, principal=READER, scopes=["kg:read"])
    # SQL and GraphQL ask for a right of their own, which this caller lacks.
    for name in ("Uql", "Sparql", "CypherQuery"):
        language, send = SENT[
            f"Method{name}Params.{'text' if name == 'Uql' else 'query'}"
        ]
        texts, refusal = LANGUAGES[language]
        assert refusal is not None
        for text in texts(100_000):
            client = SyncMedullaClient.connect(
                socket_path=socket_path, verified_context=context
            )
            try:
                assert refusal in said(send, client, text), (name, text[:60])
            finally:
                client.close()
    assert clean_graph.nodes.has("deep-1")


# spec: MEDULLA-FEDERATED-QUERY-R769.2
@pytest.mark.parametrize("depth", [20, 40, 300, 20_000])
def test_a_plan_in_the_request_has_the_bound_of_a_text(
    clean_graph: SyncMedullaClient, depth: int
) -> None:
    """A tree that no parser has seen is refused before it is planned."""
    clean_graph.nodes.add("deep-1", {"type": "Deep", "a": 1})
    pred: dict[str, object] = {"Eq": {"prop": "a", "value": "2"}}
    for _ in range(depth):
        pred = {"Not": {"pred": pred}}
    ops = [{"Scan": {"label": "Deep"}}, {"Filter": {"preds": [pred]}}]

    def send(client: SyncMedullaClient, _: str) -> object:
        return client._send("UnifiedQuery", {"plan": {"ops": ops}})

    answer = said(send, clean_graph, "")
    assert (answer == "") == (depth == 20), answer[:300]
    assert clean_graph.nodes.has("deep-1")


# spec: MEDULLA-FEDERATED-QUERY-R769
def test_the_queries_the_engine_writes_itself_are_within_the_bounds(
    clean_graph: SyncMedullaClient,
) -> None:
    """Long lists and a union over many sources stay far below the bounds."""
    clean_graph.nodes.add("deep-1", {"type": "Deep", "a": 1})
    names = ", ".join(f"'n{n}'" for n in range(10_000)) + ", 'deep-1'"
    rows = " UNION ALL ".join(f"SELECT {n} AS n" for n in range(222))
    held = clean_graph.query.sql(f"SELECT COUNT(*) AS n FROM ({rows}) AS t")
    assert "222" in str(held)
    assert (
        said(
            SENT["MethodUqlParams.text"][1],
            clean_graph,
            (f"MATCH (:Deep) |> WHERE id IN ({names})"),
        )
        == ""
    )
    values = " ".join(f"<urn:n{n}>" for n in range(10_000))
    query = f"SELECT ?s WHERE {{ VALUES ?s {{ {values} }} ?s ?p ?o }}"
    assert said(SENT["MethodSparqlParams.query"][1], clean_graph, query) == ""
    shapes = "".join(
        f"<urn:S{n}> <urn:p> [ <urn:q> [ <urn:r> 1 ] ] .\n" for n in range(5_000)
    )
    assert said(SENT["MethodAddTriplesParams.turtle"][1], clean_graph, shapes) == ""


# spec: MEDULLA-FEDERATED-QUERY-R770
def test_an_algorithm_above_a_setting_is_refused_by_name(
    clean_graph: SyncMedullaClient,
) -> None:
    clean_graph.nodes.add("deep-1", {"type": "Deep", "a": 1})
    assert clean_graph.analytics.pagerank(iterations=10_000)
    with pytest.raises(Exception, match="ALGORITHM_LIMIT_EXCEEDED.*graph.algorithm_r"):
        clean_graph.analytics.pagerank(iterations=10_001)


# spec: MEDULLA-FEDERATED-QUERY-R770.1
@pytest.mark.parametrize(
    ("family", "asked"),
    [
        ("associate", {"transactions": [[str(n) for n in range(200)]]}),
        ("sequence", {"sequences": [[str(n) for n in range(200)]]}),
        ("forecast", {"values": [1.0, 2.0, 3.0, 4.0], "horizon": 2**62}),
        ("anomaly", {"values": [1.0, 2.0], "algorithm": "isoforest", "n_trees": 2**62}),
        ("text", {"docs": [["a", "b"]], "algorithm": "nmf", "k": 2**62}),
        ("subgraph", {"min_support": 0.0, "max_edges": 12}),
    ],
)
def test_a_mining_call_above_its_room_is_refused_by_name(
    clean_graph: SyncMedullaClient, family: str, asked: dict[str, object]
) -> None:
    clean_graph.nodes.add("deep-0", {"type": "Deep"})
    for n in range(1, 41):
        clean_graph.nodes.add(f"deep-{n}", {"type": "Deep"})
        clean_graph.edges.add("deep-0", f"deep-{n}", {"relationship": "to"})
    with pytest.raises(Exception, match=r"ALGORITHM_LIMIT_EXCEEDED.*\(mining\."):
        getattr(clean_graph.mining, family)(**asked)
    # The same server answers a call of the same family that fits.
    row = clean_graph.mining.associate(transactions=[["a", "b"], ["a", "b"]])
    assert row
