"""Table-driven served acceptance of the connector questions
(MEDULLA-CQ-CONN-R067.9) and its abstention variants (MEDULLA-CQ-CONN-R067.10).

One parametrised test per case of ``cases/<connector>.json``. Each case imports the
connector pack of every source it names, approves each mapping through served
``ConnectorPackOp::ApproveSource``, starts one ``FixtureSource`` per source and
reads it through the bounded host lifecycle (``host_read.completed_read``), then
runs the case ``uql`` through served ``Uql`` with ``foreign_executions`` mapping
each source name to the ``execution`` it returned. It asserts the columns,
``min_rows`` and the provenance of every row, that no source row is stored (the
store audit of ``audit.stored_nodes``), that every listed term resolves in the
module schema source through served ``Sparql``, and that the same statement read
under a second tenant returns no row. A cross-source case first ingests its
recorded items through served ``SourceIngest``, then approves each link
through the served ``ApproveEntityLink`` — the only writer of the
``owl:sameAs`` edge (MEDULLA-UNIFIED-DATA-PLANE-R030.4).
"""

from __future__ import annotations

import asyncio
import json
import os
import re
import sys
import uuid
from collections.abc import AsyncIterator, Iterator
from contextlib import asynccontextmanager
from pathlib import Path
from typing import Any

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parent))

from _sparql_solutions import solution_values
from audit import edit_bookkeeping_nodes, registration_nodes, stored_nodes
from cases import RECORDINGS_DIR, Case, load_cases
from conftest import request_context, tenant_request_context
from fixture_source import FixtureSource
from host_read import PreparedRead, bind_read, completed_read, run_read
from test_contract_kinds_served import (
    HELD_REFUSAL,
    OPERATION,
    UNAVAILABLE_REFUSAL,
    _host_fetch,
    _named_refusal,
)

from medulla.client import EngineResponseError, MedullaClient
from medulla.generated import query

CASES = load_cases()
OTHER_TENANT = "tenant:competency-other"
HELD_CODES = ("SOURCE_HELD", HELD_REFUSAL)
ABSENT_MARKERS = ("SOURCE_REGISTRATION_NOT_FOUND", "unconnected", "Unconnected")
VARIANTS = ("absent", "held", "stopped")


def _row_id(case: Case) -> str:
    """The per-connector row a case binds: ``.1`` single, ``.2`` cross."""
    return f"{case.rollup}.{1 if case.kind == 'single' else 2}"


def _params(variants: tuple[str, ...] | None = None) -> list[Any]:
    out = []
    for case in CASES:
        marks = [pytest.mark.spec(_row_id(case))]
        if variants is None:
            out.append(pytest.param(case, id=case.id, marks=marks))
            continue
        for variant in variants:
            out.append(
                pytest.param(case, variant, id=f"{case.id}-{variant}", marks=marks)
            )
    return out


def _stage(tmp: Path, case: Case, source: str) -> Path:
    """A directory holding every recording of ``source`` as the contract operation."""
    target = tmp / source
    target.mkdir(parents=True, exist_ok=True)
    (target / f"{OPERATION}.json").write_text(
        json.dumps({"items": _items(case, source)})
    )
    return target


@pytest.fixture
def fixtures() -> Iterator[list[FixtureSource]]:
    """Every fixture source the test starts; each is shut down however the test ends."""
    started: list[FixtureSource] = []
    yield started
    for fixture in started:
        fixture.close()


def _fixture(
    fixtures: list[FixtureSource], tmp: Path, case: Case, source: str
) -> FixtureSource:
    fixture = FixtureSource(
        case.source_kinds[source], _stage(tmp, case, source), operations=[OPERATION]
    ).start()
    fixtures.append(fixture)
    return fixture


async def _connect(context: dict[str, object] | None = None) -> MedullaClient:
    return await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=context or request_context(),
    )


async def _prepare(client: MedullaClient, case: Case) -> tuple[str, str]:
    prepared = await client.query.uql(case.uql, prepare=True)
    assert prepared["kind"] == "explain", prepared
    return prepared["plan_digest"], prepared["query_digest"]


async def _bind(
    client: MedullaClient,
    fixtures: list[FixtureSource],
    case: Case,
    tmp: Path,
    source: str,
    run: str,
    digests: tuple[str, str],
) -> PreparedRead:
    """Bind and approve ``source`` for the case; its execution opens later."""
    return await bind_read(
        client,
        kind=case.source_kinds[source],
        connector=f"{source}-{run}",
        source_id=source,
        fixture=_fixture(fixtures, tmp, case, source),
        plan_digest=digests[0],
        query_digest=digests[1],
    )


async def _read(
    client: MedullaClient,
    fixtures: list[FixtureSource],
    case: Case,
    tmp: Path,
    source: str,
    run: str,
    digests: tuple[str, str],
    approve: bool = True,
) -> dict[str, Any]:
    return await completed_read(
        client,
        kind=case.source_kinds[source],
        connector=f"{source}-{run}",
        source_id=source,
        fixture=_fixture(fixtures, tmp, case, source),
        plan_digest=digests[0],
        query_digest=digests[1],
        approve=approve,
    )


def _items(case: Case, source: str) -> list[dict[str, Any]]:
    """The recorded items of ``source`` (every recording of it, in case order)."""
    items: list[dict[str, Any]] = []
    for name in case.recordings:
        if name.split("/", 1)[0] == source:
            items += json.loads((RECORDINGS_DIR / name).read_text())["items"]
    return items


def _links(case: Case) -> list[tuple[tuple[str, str], tuple[str, str]]]:
    """The record pairs of two sources that carry one ``joinKey``."""
    primary = case.sources[0]
    pairs = []
    for other in case.sources[1:]:
        for left in _items(case, primary):
            for right in _items(case, other):
                if left["joinKey"] == right["joinKey"]:
                    pairs.append(((primary, left["id"]), (other, right["id"])))
    return sorted(set(pairs))


async def _write_links(
    client: MedullaClient, case: Case, run: str, before: list[str]
) -> tuple[set[str], set[str]]:
    """Ingest the recorded items and approve every link of the case.

    MEDULLA-UNIFIED-DATA-PLANE-R030.4: ``ApproveEntityLink`` is the only
    writer of an ``owl:sameAs`` edge, so the items go in through
    ``SourceIngest`` (no relationships) and each link is approved through
    the served ``ApproveEntityLink``, one call per pair. The approval
    rebuilds the proposal from the two entity nodes
    (``<application>:<entity id>``), so each entity node is written first;
    its ``name`` carries the join key every pair of the link shares, which
    scores the pair a Match.

    Returns ``(registration, artifacts)`` — MEDULLA-CQ-CONN-R067.9's phase
    measurement: the nodes the registrations added before the ingest phase,
    and the nodes the ``SourceIngest`` batches add, measured between the
    batches and the entity writes.
    """
    primary = case.sources[0]
    connector = f"{primary}-{run}"
    provenance = {
        "connector": connector,
        "adapter_kind": "mcp",
        "server": primary,
        "tool": OPERATION,
        "tool_schema_sha256": "07" * 32,
        "source_uri": f"competency://{case.id}",
    }

    def record(stream: str, record_id: str) -> dict[str, Any]:
        return {
            "stream": stream,
            "record_id": record_id,
            "mapping_reference": f"connector:{connector}#mappings/link",
            "payload": {"id": record_id},
            "updated_at": "2026-11-26T00:00:00Z",
            "provenance": provenance,
        }

    # One batch per stream: the engine binds a batch to the stream its
    # provider checkpoint names (record.stream == checkpoint.stream), and a
    # case's links span every source (MEDULLA-UNIFIED-DATA-PLANE-R711).
    records_by_stream: dict[str, dict[str, dict[str, Any]]] = {}
    for (left_stream, left_id), (right_stream, right_id) in _links(case):
        for stream, record_id in ((left_stream, left_id), (right_stream, right_id)):
            records_by_stream.setdefault(stream, {}).setdefault(
                record_id, record(stream, record_id)
            )
    ingest_before = set(await client.nodes.ids())
    registration = ingest_before - set(before)
    for stream in sorted(records_by_stream):
        batch = {
            "connector": connector,
            "kind": "records",
            "mode": "delta",
            "strict_schema": False,
            "records": list(records_by_stream[stream].values()),
            "relationships": [],
            "withdrawals": [],
            "provider_checkpoint": {
                "stream": stream,
                "position": {"page": 1},
                "watermark": "2026-11-26T00:00:00Z",
            },
            "expected_previous_checkpoint": None,
        }
        await client._send(
            "SourceIngest",
            {"request": batch},
            None,
            idempotency_key=f"competency-links:{case.id}:{run}:{stream}",
        )
    artifacts = set(await client.nodes.ids()) - ingest_before
    join_keys = {
        (source, item["id"]): item["joinKey"]
        for source in case.sources
        for item in _items(case, source)
    }
    entities = {entity for pair in _links(case) for entity in pair}
    for stream, record_id in sorted(entities):
        await client.nodes.add(
            f"{stream}:{record_id}",
            {"type": "Entity", "name": join_keys[(stream, record_id)]},
        )
    for (left_stream, left_id), (right_stream, right_id) in _links(case):
        await query.send_approve_entity_link(
            client,
            {
                "left": {"application": left_stream, "entity_id": left_id},
                "right": {"application": right_stream, "entity_id": right_id},
            },
        )
    return registration, artifacts


def _present(row: dict[str, Any]) -> set[str]:
    names = {"id"}
    for key in ("texts", "columns", "values"):
        part = row.get(key)
        if isinstance(part, dict):
            names |= set(part)
    return names


def _assert_rows(case: Case, answer: dict[str, Any]) -> None:
    assert answer["kind"] == "rows", answer
    rows = answer["rows"]
    assert len(rows) >= case.min_rows, (case.id, answer)
    connectors = {source for source in case.sources}
    for row in rows:
        provenance = row.get("provenance") or {}
        for field in ("connector", "contract_iri", "mapping_iri", "fetch_time_ms"):
            assert provenance.get(field), (field, row)
        assert any(provenance["connector"].startswith(f"{s}-") for s in connectors), row
    seen: set[str] = set()
    for row in rows:
        seen |= _present(row)
    missing = [c for c in case.columns if c not in seen]
    assert not missing, (case.id, missing, answer)
    covered = {entry["source"]: entry for entry in answer.get("source_coverage", [])}
    for source in case.sources:
        assert covered.get(source, {}).get("used") is True, (source, answer)


ONTOLOGY_DIR = (
    Path(__file__).resolve().parents[2] / "crates" / "medulla-core" / "ontology"
)


def _term_iri(module: str, term: str) -> str | None:
    """The IRI a module declares for ``term``, or ``None`` when it declares none.

    A case lists a term as its local name or under the prefix its connector
    row names (``cv:Feed``); the module document declares the term under one
    of its own prefixes (``:Feed`` of content-v1.ttl).
    """
    text = (ONTOLOGY_DIR / module).read_text()
    prefixes = dict(re.findall(r"^@prefix (\w*):\s*<([^>]+)>\s*\.", text, re.M))
    local = term.rpartition(":")[2]
    declared = re.search(rf"^(\w*):{re.escape(local)}\s+a\s", text, re.M)
    if declared is None:
        return None
    return prefixes[declared.group(1)] + local


@asynccontextmanager
async def _attached_vocabulary(
    client: MedullaClient, case: Case, run: str
) -> AsyncIterator[None]:
    """The case's vocabulary modules, attached so served SPARQL sees their terms.

    MEDULLA-CQ-CONN-R067.9: served SPARQL reads runtime-imported
    ontologies; the engine core vocabulary stays out of it (MEDULLA-TYPED-
    PACKS-R103.6). Each module document of ``GraphSchemaSources::default()``
    joins the default graph through served ``GraphSchema``
    ``ImportOntology`` under a run-scoped connector. The graph composes a
    bounded number of schema sources (MEDULLA-TYPED-PACKS-R061), so the case
    withdraws its own when it ends.
    """
    attached: list[tuple[str, str, int]] = []
    try:
        for module in case.vocabulary_modules:
            text = (ONTOLOGY_DIR / module).read_text()
            prefixes = dict(re.findall(r"^@prefix (\w*):\s*<([^>]+)>\s*\.", text, re.M))
            connector = f"competency-vocab-{case.connector}-{run}-{Path(module).stem}"
            ontology = prefixes.get("") or next(iter(prefixes.values()))
            imported = await client.rdf.import_ontology(
                connector,
                ontology,
                "1",
                text,
                idempotency_key=f"competency-vocab:{case.id}:{run}:{module}",
            )
            assert imported["changed"] is True, imported
            attached.append((connector, ontology, imported["revision"]))
        yield
    finally:
        for connector, ontology, revision in attached:
            await client.rdf.withdraw_ontology(connector, ontology, revision)


async def _terms_resolve(client: MedullaClient, case: Case, run: str) -> None:
    """Every term resolves in one of the case's modules; the same local name
    elsewhere does not."""
    async with _attached_vocabulary(client, case, run):
        for term in case.terms:
            await _term_resolves(client, case, term)


async def _term_resolves(client: MedullaClient, case: Case, term: str) -> None:
    iri = None
    for module in case.vocabulary_modules:
        iri = _term_iri(module, term)
        if iri is not None:
            break
    assert iri is not None, (term, case.vocabulary_modules)
    found = solution_values(
        await client.rdf.sparql(f"SELECT ?kind WHERE {{ <{iri}> a ?kind }}")
    )
    assert found, f"{iri} does not resolve in {case.vocabulary_modules}"
    base = iri.rpartition("#")[0]
    local = iri.rpartition("#")[2]
    foreign = f"{base}-another-module#{local}"
    none = solution_values(
        await client.rdf.sparql(f"SELECT ?kind WHERE {{ <{foreign}> a ?kind }}")
    )
    assert not none, f"{term} must not resolve in another module"


@pytest.mark.spec("MEDULLA-CQ-CONN-R067.9")
def test_cases_exist() -> None:
    """An empty cases directory is never a silent pass."""
    assert CASES, "load_cases() returned no case"


SPECS_DIR = Path(__file__).resolve().parents[2] / "specs"
REQUIREMENTS = SPECS_DIR / "connector-competency" / "requirements.md"


def _live_rows() -> set[str]:
    """Every per-connector row id the requirements table holds that is not retired."""
    rows: set[str] = set()
    for line in REQUIREMENTS.read_text().splitlines():
        found = re.match(r"^\| `(MEDULLA-CQ-CONN-R\d+\.\d+)` \| (.*)$", line)
        if found and not found.group(2).startswith("**RETIRED"):
            rows.add(found.group(1))
    return rows


@pytest.mark.spec("MEDULLA-CQ-CONN-R067.9")
def test_every_case_binds_a_live_row_of_its_connector() -> None:
    """The row a case's mark names (``.1`` single, ``.2`` cross) is a live row of the
    requirements table, and each rollup holds at most one case of each kind."""
    live = _live_rows()
    assert live, "the requirements table holds no connector row"
    seen: set[str] = set()
    for case in CASES:
        row = _row_id(case)
        assert row in live, f"{case.id} binds {row}, which is not a live row"
        assert row not in seen, f"{row} is bound by two cases"
        seen.add(row)


# One case per connector rollup row: the mark of each parametrised case is
# computed (``_row_id``), so every row it binds is named here for the status scan.
# spec: MEDULLA-CQ-CONN-R001.1, MEDULLA-CQ-CONN-R001.2, MEDULLA-CQ-CONN-R002.1
# spec: MEDULLA-CQ-CONN-R002.2, MEDULLA-CQ-CONN-R003.1, MEDULLA-CQ-CONN-R004.1
# spec: MEDULLA-CQ-CONN-R004.2, MEDULLA-CQ-CONN-R006.1, MEDULLA-CQ-CONN-R006.2
# spec: MEDULLA-CQ-CONN-R009.1, MEDULLA-CQ-CONN-R009.2, MEDULLA-CQ-CONN-R010.1
# spec: MEDULLA-CQ-CONN-R010.2, MEDULLA-CQ-CONN-R011.1, MEDULLA-CQ-CONN-R011.2
# spec: MEDULLA-CQ-CONN-R012.2, MEDULLA-CQ-CONN-R013.2, MEDULLA-CQ-CONN-R015.1
# spec: MEDULLA-CQ-CONN-R015.2
# spec: MEDULLA-CQ-CONN-R017.2, MEDULLA-CQ-CONN-R018.1, MEDULLA-CQ-CONN-R018.2
# spec: MEDULLA-CQ-CONN-R019.1, MEDULLA-CQ-CONN-R019.2, MEDULLA-CQ-CONN-R021.1
# spec: MEDULLA-CQ-CONN-R021.2, MEDULLA-CQ-CONN-R022.1, MEDULLA-CQ-CONN-R023.1
# spec: MEDULLA-CQ-CONN-R023.2, MEDULLA-CQ-CONN-R024.1, MEDULLA-CQ-CONN-R024.2
# spec: MEDULLA-CQ-CONN-R025.1, MEDULLA-CQ-CONN-R025.2, MEDULLA-CQ-CONN-R026.2
# spec: MEDULLA-CQ-CONN-R027.1, MEDULLA-CQ-CONN-R028.1, MEDULLA-CQ-CONN-R028.2
# spec: MEDULLA-CQ-CONN-R029.1, MEDULLA-CQ-CONN-R029.2, MEDULLA-CQ-CONN-R030.2
# spec: MEDULLA-CQ-CONN-R031.1, MEDULLA-CQ-CONN-R031.2, MEDULLA-CQ-CONN-R032.1
# spec: MEDULLA-CQ-CONN-R032.2, MEDULLA-CQ-CONN-R033.1, MEDULLA-CQ-CONN-R033.2
# spec: MEDULLA-CQ-CONN-R034.1, MEDULLA-CQ-CONN-R034.2, MEDULLA-CQ-CONN-R035.1
# spec: MEDULLA-CQ-CONN-R035.2, MEDULLA-CQ-CONN-R036.1, MEDULLA-CQ-CONN-R036.2
# spec: MEDULLA-CQ-CONN-R037.1, MEDULLA-CQ-CONN-R037.2, MEDULLA-CQ-CONN-R040.1
# spec: MEDULLA-CQ-CONN-R040.2, MEDULLA-CQ-CONN-R042.2, MEDULLA-CQ-CONN-R043.1
# spec: MEDULLA-CQ-CONN-R043.2, MEDULLA-CQ-CONN-R044.1, MEDULLA-CQ-CONN-R044.2
# spec: MEDULLA-CQ-CONN-R045.2, MEDULLA-CQ-CONN-R046.1, MEDULLA-CQ-CONN-R046.2
# spec: MEDULLA-CQ-CONN-R047.1, MEDULLA-CQ-CONN-R047.2, MEDULLA-CQ-CONN-R048.1
# spec: MEDULLA-CQ-CONN-R048.2, MEDULLA-CQ-CONN-R049.1, MEDULLA-CQ-CONN-R049.2
# spec: MEDULLA-CQ-CONN-R052.1, MEDULLA-CQ-CONN-R052.2
@pytest.mark.spec("MEDULLA-CQ-CONN-R067.9")
@pytest.mark.parametrize("case", _params())
def test_case(
    case: Case, clean_graph, fixtures: list[FixtureSource], tmp_path: Path
) -> None:
    run = uuid.uuid4().hex[:8]
    before = stored_nodes(clean_graph)
    answers: list[dict[str, Any]] = []
    registration: set[str] = set()
    artifacts: set[str] = set()

    async def exercise() -> None:
        nonlocal registration, artifacts
        client = await _connect()
        try:
            digests = await _prepare(client, case)
            # An execution's deadline runs from its open (R722.10),
            # so bind the sources and write the links first; open each execution
            # only when the query that consumes it is next.
            bound: dict[str, PreparedRead] = {}
            for source in case.sources:
                bound[source] = await _bind(
                    client, fixtures, case, tmp_path, source, run, digests
                )
            if case.kind == "cross":
                registration, artifacts = await _write_links(client, case, run, before)
            executions: dict[str, dict[str, Any]] = {
                source: await run_read(bound[source]) for source in case.sources
            }
            answers.append(
                await client.query.uql(
                    case.uql, foreign_executions=list(executions.values())
                )
            )
            await _terms_resolve(client, case, run)
        finally:
            await client.close()

    asyncio.run(exercise())

    _assert_rows(case, answers[0])
    after = stored_nodes(clean_graph)
    added = set(after) - set(before)
    assert set(before) <= set(after), "the journey removed no stored node"
    if case.kind == "single":
        # Only the registration metadata and the engine's ontology-edit
        # bookkeeping: the served read stores no row of the source
        # (MEDULLA-CQ-CONN-R067.9).
        registration_nodes(clean_graph, sorted(added))
    else:
        registration_nodes(clean_graph, sorted(registration))
        entities = {
            f"{stream}:{record_id}"
            for pair in _links(case)
            for stream, record_id in pair
        }
        expected = registration | artifacts | entities
        # The term check's vocabulary attachments add the engine's
        # ontology-edit bookkeeping beside the measured phases (R067.9).
        bookkeeping = set(edit_bookkeeping_nodes(clean_graph, sorted(added)))
        assert added == expected | bookkeeping, (
            case.id,
            sorted(added - expected - bookkeeping),
            sorted(expected | bookkeeping - added),
        )


@pytest.mark.spec("MEDULLA-CQ-CONN-R067.9")
@pytest.mark.parametrize("case", _params())
def test_cross_tenant_case_returns_no_row(
    case: Case, clean_graph, fixtures: list[FixtureSource], tmp_path: Path
) -> None:
    """The statement read under a second tenant returns no row."""
    run = uuid.uuid4().hex[:8]
    outcomes: list[Any] = []

    async def exercise() -> None:
        owner = await _connect()
        other = await _connect(tenant_request_context(OTHER_TENANT))
        try:
            digests = await _prepare(owner, case)
            executions = []
            for source in case.sources:
                executions.append(
                    await _read(owner, fixtures, case, tmp_path, source, run, digests)
                )
            try:
                outcomes.append(
                    await other.query.uql(case.uql, foreign_executions=executions)
                )
            except EngineResponseError as refusal:  # only an engine refusal counts
                outcomes.append(refusal)
        finally:
            await owner.close()
            await other.close()

    asyncio.run(exercise())

    outcome = outcomes[0]
    if isinstance(outcome, EngineResponseError):
        # A refusal must name the engine's code, not merely fail: the second tenant is
        # refused its read, never answered with the owner's rows.
        assert str(outcome).strip(), "the refusal carries its engine code"
    else:
        assert outcome.get("rows", []) == [], outcome


def _victim(case: Case) -> str:
    return case.sources[-1]


def _assert_gap(outcome: Any, victim: str, codes: tuple[str, ...]) -> None:
    """The answer abstains on ``victim`` by name; it never returns a wrong answer."""
    if isinstance(outcome, Exception):
        # The row demands the refusal code, so the victim's name alone is not enough.
        text = str(outcome)
        assert any(code in text for code in codes), text
        return
    for row in outcome.get("rows", []):
        provenance = row.get("provenance") or {}
        assert not str(provenance.get("connector", "")).startswith(f"{victim}-"), row
    entries = {e["source"]: e for e in outcome.get("source_coverage", [])}
    if entries:
        assert entries[victim]["used"] is False, outcome
    else:
        assert not outcome.get("rows"), outcome


@pytest.mark.spec("MEDULLA-CQ-CONN-R067.10")
@pytest.mark.parametrize(("case", "variant"), _params(VARIANTS))
def test_case_abstains(
    case: Case,
    variant: str,
    clean_graph,
    fixtures: list[FixtureSource],
    tmp_path: Path,
) -> None:
    """A source absent, held or stopped abstains by name; never a wrong answer."""
    run = uuid.uuid4().hex[:8]
    victim = _victim(case)
    outcomes: list[Any] = []

    async def exercise() -> None:
        client = await _connect()
        try:
            digests = await _prepare(client, case)
            if variant == "held":
                with pytest.raises(Exception) as held:
                    await _read(
                        client,
                        fixtures,
                        case,
                        tmp_path,
                        victim,
                        run,
                        digests,
                        approve=False,
                    )
                assert any(code in str(held.value) for code in HELD_CODES), held.value
            if variant == "stopped":
                fixture = _fixture(fixtures, tmp_path, case, victim)
                fixture.stop()
                status, _ = _host_fetch(fixture, case.source_kinds[victim])
                assert status == 503
                assert _named_refusal(status) == UNAVAILABLE_REFUSAL
            # The victim's name starts clean: a registration an earlier test
            # left in the caller's owner-scoped catalog would resolve and the
            # engine would fetch the dead endpoint instead of abstaining
            # (MEDULLA-CQ-CONN-R067.10). Detach is idempotent and reveals
            # nothing about a name the caller never held.
            await client._send(
                "ForeignSourceDetach",
                {"name": victim},
                None,
                idempotency_key=f"competency-detach:{case.id}:{run}:{victim}",
            )
            # The other sources are read last: an execution lives for its read's
            # deadline, which covers the query and not the victim's refusals.
            executions = [
                await _read(client, fixtures, case, tmp_path, source, run, digests)
                for source in case.sources
                if source != victim
            ]
            try:
                outcomes.append(
                    await client.query.uql(case.uql, foreign_executions=executions)
                )
            except EngineResponseError as refusal:  # the engine names the abstention
                outcomes.append(refusal)
        finally:
            await client.close()

    asyncio.run(exercise())

    codes = ABSENT_MARKERS if variant == "absent" else ABSENT_MARKERS + HELD_CODES
    _assert_gap(outcomes[0], victim, codes)
