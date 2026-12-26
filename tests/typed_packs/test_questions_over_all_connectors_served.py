"""One question over all connectors gets one whole answer.

Four small packs whose answers are known by hand, or with ``MEDULLA_TEST_PACKS`` a
folder of real packs with the answers a separate reader took from them
(``fleet_support``). The engine is loaded once, asked, started again and asked the same.
"""

from __future__ import annotations

import time
from collections.abc import Iterator
from dataclasses import dataclass

import pytest
from conftest import TEST_AGENT_ID, TEST_SIGNER_KEY, request_context
from fleet_support import (
    GRAPH,
    PACKS,
    PREFIXES,
    Asker,
    Fleet,
    Question,
    asker,
    loaded,
    pack_graph,
    restarted,
    the_fleet,
)

FIRST_SECONDS, NEXT_SECONDS = 5.0, 1.0
PERSON = "service:fleet-person"
ROLE = "suite:fleet-reader"
CLASSES = Question(
    "the number of classes",
    "SELECT (COUNT(DISTINCT ?class) AS ?n) WHERE { ?class a owl:Class }",
    [],
)


@dataclass
class Asked:
    """A fleet that was loaded, asked and started again."""

    fleet: Fleet
    before: dict[str, list[tuple[str, ...]]]
    first: list[tuple[str, ...]]
    first_seconds: float
    found: Asker


@pytest.fixture(scope="module")
def asked(tmp_path_factory: pytest.TempPathFactory) -> Iterator[Asked]:
    folder = tmp_path_factory.mktemp("fleet")
    fleet = the_fleet()
    questions = [*fleet.questions, CLASSES]
    with loaded(folder, fleet.packs) as found:
        before = found.answers(questions)
    with restarted(folder) as found:
        started = time.monotonic()
        first = found.ask(CLASSES)
        seconds = time.monotonic() - started
        yield Asked(fleet, before, first, seconds, found)


def _wrong(asked: Asked, questions: list[Question]) -> dict[str, dict[str, object]]:
    """The questions whose answer is not the expected one, before or after the start."""
    wrong = {}
    for question in questions:
        rows = sorted(question.rows)
        after = asked.found.ask(question)
        if not asked.before[question.name] == after == rows:
            given = {"before": asked.before[question.name], "after": after}
            wrong[question.name] = {"expected": rows, **given}
    return wrong


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R106.24")
def test_tools_are_found_by_class_consequence_and_need(asked: Asked) -> None:
    assert _wrong(asked, asked.fleet.questions) == {}


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R106.24")
def test_a_tool_without_the_statement_is_counted_as_unknown(asked: Asked) -> None:
    entries = [entry for pack in asked.fleet.packs for entry in pack.entries]
    facts = [entry.annotations for entry in entries if entry.kind.value == "tool"]
    silent = {
        "destructive": sum(one.destructive_hint is None for one in facts),
        "read_only": sum(one.read_only_hint is None for one in facts),
        "cost": sum(one.cost is None for one in facts),
        "side_effects": sum(one.side_effects is None for one in facts),
    }
    for column, number in silent.items():
        rows = asked.found.sql(
            f"SELECT count(*) AS n FROM connector_tools WHERE {column} IS NULL"
        )
        assert rows == [(str(number),)], column


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R767")
def test_a_path_over_the_class_tree_goes_through_the_core(asked: Asked) -> None:
    core = "https://knuckles-team.github.io/ontology/core#"
    # The core says that a contractor is a person; no pack of the fleet does.
    path = Question(
        "contractor",
        f"ASK {{ <{core}Contractor1099> rdfs:subClassOf <{core}Person> }}",
        [],
    )
    result = asked.found.client.rdf.sparql(_prefixed(path.text))
    assert _truth(result), result
    trees = [q for q in asked.fleet.questions if "rdfs:subClassOf" in q.text]
    assert trees
    assert _wrong(asked, trees) == {}


def _prefixed(text: str) -> str:
    return PREFIXES + text


def _truth(result: object) -> bool:
    boolean = getattr(result, "boolean", None)
    if boolean is not None:
        return bool(boolean)
    rows = result.rows  # type: ignore[attr-defined]
    return bool(rows) and rows[0][0].value == "true"


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R767")
def test_the_statements_of_the_core_change_no_count_and_no_export(asked: Asked) -> None:
    core = "https://knuckles-team.github.io/ontology/core#"
    # The core declares its classes, and a count of the classes has none of them.
    of_core = asked.found.sparql(
        "SELECT ?class WHERE { ?class a owl:Class ."
        f' FILTER(STRSTARTS(STR(?class), "{core}")) }}'
    )
    assert of_core == []
    every = asked.found.sparql(
        f"SELECT ?s WHERE {{ ?s ?p <{core}Person> ."
        f" FILTER(?s = <{core}Contractor1099>) }}"
    )
    assert every == [], "a pattern with an open predicate reads what the graphs state"
    if not PACKS:
        declared = sum(
            entry.body.count(b" a owl:Class")
            for pack in asked.fleet.packs
            for entry in pack.entries
        )
        assert asked.first == [(str(declared),)]


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R768")
def test_the_first_question_after_a_start_reads_every_connector(asked: Asked) -> None:
    assert asked.first == asked.before[CLASSES.name]
    started = time.monotonic()
    again = asked.found.ask(CLASSES)
    seconds = time.monotonic() - started
    print(f"first {asked.first_seconds:.2f} s, again {seconds:.2f} s")
    assert again == asked.first
    assert asked.first_seconds < FIRST_SECONDS
    assert seconds < NEXT_SECONDS


def _seen(asked: Asked, person: Asker, connector: str) -> list[str]:
    """The classes that the connector alone states and the person is shown.

    The catalog says of a class that it is one; what is above it only the pack says.
    """
    rows = person.sparql(
        "SELECT DISTINCT ?class WHERE { ?class a owl:Class ; rdfs:subClassOf ?over }"
    )
    stated = asked.fleet.stated["owl:Class"]
    return sorted(name for (name,) in rows if stated.get(name) == connector)


@pytest.fixture
def person(asked: Asked) -> Iterator[Asker]:
    """A person who may read the graph of the fleet and of each pack."""
    system = asked.found.client
    system.rbac.add_role(ROLE)
    graphs = [GRAPH, *(pack_graph(pack.connector) for pack in asked.fleet.packs)]
    for graph in graphs:
        system.rbac.add_grant(ROLE, {"Graph": graph}, "Read", "Allow")
    system.consensus.register_identity(
        PERSON,
        "Agent",
        [],
        [ROLE],
        signer_id=TEST_AGENT_ID,
        signer_key=TEST_SIGNER_KEY,
    )
    with asker(asked.found.socket_path, request_context(agent_id=PERSON)) as found:
        yield found
    for grant in system.rbac.list()["grants"]:
        if grant["role"] == ROLE and grant["effect"] == "Deny":
            system.rbac.remove_grant(ROLE, grant["resource"], "Read", "Deny")


def _with_classes(fleet: Fleet) -> list[str]:
    stating = set(fleet.stated["owl:Class"].values())
    return [p.connector for p in fleet.packs if p.connector in stating][:2]


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R768")
def test_a_denied_connector_is_neither_opened_nor_named(
    asked: Asked, person: Asker
) -> None:
    denied, other = _with_classes(asked.fleet)
    resource = {"Graph": pack_graph(denied)}
    asked.found.client.rbac.add_grant(ROLE, resource, "Read", "Deny")
    assert _seen(asked, asked.found, denied)
    assert not _seen(asked, person, denied)
    assert _seen(asked, person, other)
    explained = person.client.rdf.sparql(
        _prefixed("SELECT ?class WHERE { ?class a owl:Class }"), explain=True
    )
    text = explained.model_dump_json()
    assert f"urn:scion:{denied}:" not in text
    assert pack_graph(denied) not in text


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R768.1")
def test_a_right_taken_away_counts_at_the_next_question(
    asked: Asked, person: Asker
) -> None:
    taken, other = _with_classes(asked.fleet)
    resource = {"Graph": pack_graph(taken)}
    assert _seen(asked, person, taken) and _seen(asked, person, other)
    asked.found.client.rbac.add_grant(ROLE, resource, "Read", "Deny")
    assert not _seen(asked, person, taken)
    assert _seen(asked, person, other)
    asked.found.client.rbac.remove_grant(ROLE, resource, "Read", "Deny")
    assert _seen(asked, person, taken)
