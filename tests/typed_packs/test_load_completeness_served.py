"""A load is complete when each kind of content is in the store, the graph and SQL.

The expected numbers are counted in the packs (``fleet_support.counts``), not asked of
the engine. ``MEDULLA_TEST_PACKS`` runs the same over a folder of real packs.
"""

from __future__ import annotations

import random
from pathlib import Path

import pytest
from fleet_support import RELATIONS, Asker, Fleet, counts, loaded, restarted, the_fleet

# The kinds a component of the library stands for, by the kind in its id.
STORED = ("tool", "skill", "prompt", "resource", "ontology", "seed_part", "shapes")


def _missing(found: Asker, fleet: Fleet) -> list[str]:
    """Every connector and kind whose number is not the one of the pack."""
    expected = {
        (pack.connector, kind): number
        for pack in fleet.packs
        for kind, number in counts(pack).items()
    }
    seen = {"store": found.components(), "graph": {}, "SQL": {}}
    for kind, (relation, shown_as) in RELATIONS.items():
        rows = found.sparql(
            f"SELECT ?name (COUNT(DISTINCT ?asset) AS ?n) WHERE {{"
            f" ?asset a cat:{shown_as} ; cp:ofConnector ?connector ."
            " ?connector rdfs:label ?name } GROUP BY ?name"
        )
        seen["graph"] |= {(name, kind): int(number) for name, number in rows}
        rows = found.sql(
            f"SELECT connector, count(*) AS n FROM {relation} GROUP BY connector"
        )
        seen["SQL"] |= {(name, kind): int(number) for name, number in rows}
    wrong = []
    for place, numbers in seen.items():
        shown = STORED if place == "store" else RELATIONS
        keys = {key for key in expected | numbers if key[1] in shown}
        for key in sorted(keys):
            if expected.get(key, 0) != numbers.get(key, 0):
                held, given = expected.get(key, 0), numbers.get(key, 0)
                wrong.append(f"{place}: {key} pack {held}, found {given}")
    for type_, terms in fleet.stated.items():
        rows = found.sparql(
            f"SELECT DISTINCT ?term WHERE {{ ?term a {type_} . FILTER(isIRI(?term)) }}"
        )
        seen_terms = {term for (term,) in rows}
        for term in sorted(seen_terms ^ terms.keys()):
            held = terms.get(term, "no pack")
            wrong.append(f"graph: {type_} {term} stated by {held}")
    return wrong


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R106.23")
def test_every_kind_of_a_pack_is_in_the_store_the_graph_and_sql(tmp_path: Path) -> None:
    fleet = the_fleet()
    with loaded(tmp_path, fleet.packs) as found:
        assert _missing(found, fleet) == []
    with restarted(tmp_path) as found:
        assert _missing(found, fleet) == []


@pytest.mark.spec("MEDULLA-TYPED-PACKS-R106.23")
def test_the_order_of_a_load_changes_nothing(tmp_path: Path) -> None:
    fleet = the_fleet()
    mixed = list(fleet.packs)
    random.Random(7).shuffle(mixed)
    given = {}
    for name, order in (
        ("as given", fleet.packs),
        ("last first", fleet.packs[::-1]),
        ("mixed", mixed),
    ):
        folder = tmp_path / name.replace(" ", "-")
        folder.mkdir()
        with loaded(folder, order) as found:
            assert _missing(found, fleet) == [], name
            given[name] = found.answers(fleet.questions)
    assert given["last first"] == given["as given"]
    assert given["mixed"] == given["as given"]
