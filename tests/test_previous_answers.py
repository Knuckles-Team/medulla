"""An answer the previous client cannot read is repaired or in the release notes.

MEDULLA-CONTRACT-R081.5. The client of a release refuses a field, a name or a value it
does not know. The fixture holds the answers that client decodes. This test compares
them with the answers of this tree, so it needs no server.
"""

from __future__ import annotations

import json
import re
from pathlib import Path
from typing import Any

import _previous_answers as previous
import pytest

pytestmark = pytest.mark.no_engine

ROOT = Path(__file__).resolve().parent.parent
FIXTURES = ROOT / "tests" / "fixtures" / "previous_release"

#: The calls whose answer has the old form unless the request asks for the full one.
#: `tests/ingest/test_previous_answers_served.py` proves it over the wire.
REPAIRED = {"send_connector_pack_status", "send_source_ingest"}


@pytest.fixture(scope="module")
def differing() -> dict[str, list[str]]:
    """What differs in each answer of the previous release."""
    recorded = json.loads((FIXTURES / "answers.json").read_text())["answers"]
    current = previous.installed_answers()
    found = {
        name: sorted(previous.differences(schema, current[name]))
        if name in current
        else ["the call is gone"]
        for name, schema in recorded.items()
    }
    return {name: rows for name, rows in found.items() if rows}


def _calls_in_the_notes() -> set[str]:
    notes = (ROOT / "CHANGELOG.md").read_text()
    section = notes.split("### Answers the 3.3.5 client cannot read", 1)[1]
    section = re.split(r"^##", section, maxsplit=1, flags=re.MULTILINE)[0]
    return set(re.findall(r"`((?:decode|send)_\w+)`", section))


@pytest.mark.spec("MEDULLA-CONTRACT-R081.5")
def test_every_changed_answer_is_repaired_or_in_the_release_notes(
    differing: dict[str, list[str]],
) -> None:
    assert _calls_in_the_notes() == set(differing) - REPAIRED
    assert set(differing) >= REPAIRED


@pytest.mark.spec("MEDULLA-CONTRACT-R081.5")
def test_no_answer_changes_without_a_decision(differing: dict[str, list[str]]) -> None:
    """The recorded differences are the decided ones.

    A new one is repaired like the ingest receipt, or it is added to the record and to
    the release notes.
    """
    decided = json.loads((FIXTURES / "changed_answers.json").read_text())
    assert differing == decided


_OLD: dict[str, Any] = {
    "type": "object",
    "title": "Row",
    "additionalProperties": False,
    "required": ["id", "kind"],
    "properties": {
        "id": {"type": "string"},
        "kind": {"type": "string", "enum": ["a", "b"]},
        "note": {"anyOf": [{"type": "string"}, {"type": "null"}], "default": None},
    },
}


@pytest.mark.spec("MEDULLA-CONTRACT-R081.5")
@pytest.mark.parametrize(
    ("change", "found"),
    [
        ({}, set()),
        ({"new": {"type": "integer"}}, {"Row.new is new"}),
        (
            {"kind": {"type": "string", "enum": ["a", "c"]}},
            {"Row.kind has the new value c"},
        ),
        ({"id": {"type": "integer"}}, {"Row.id can be integer"}),
        ({"id": None}, {"Row.id is gone"}),
    ],
)
def test_the_comparison_finds_each_kind_of_change(
    change: dict[str, Any], found: set[str]
) -> None:
    fields = {**_OLD["properties"], **change}
    new = {**_OLD, "properties": {k: v for k, v in fields.items() if v is not None}}
    assert previous.differences(_OLD, new) == found


@pytest.mark.spec("MEDULLA-CONTRACT-R081.5")
def test_a_reader_refuses_what_its_release_does_not_know() -> None:
    assert previous.refusals(_OLD, {"id": "1", "kind": "a", "note": None}) == []
    assert previous.refusals(_OLD, {"id": "1", "kind": "c"}) == [
        "answer.kind: the value 'c'"
    ]
    assert previous.refusals(_OLD, {"id": "1", "kind": "a", "new": 1}) == [
        "answer.new: not known"
    ]
    assert previous.refusals(_OLD, {"kind": "a"}) == ["answer.id: missing"]
