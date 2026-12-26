"""The shape decides what may be declared as another way, and the engine checks it.

Each case changes one statement of a good declaration. The engine reads the published
vocabulary and shapes, so the harness and the engine refuse the same declarations.
"""

from __future__ import annotations

import os
import re
from pathlib import Path

import pytest
from conftest import request_context

from medulla import ontology
from medulla.client import SyncMedullaClient

ROW = "MEDULLA-ORCH-VOCAB-R824"
REGISTRY = "crates/medulla-types-contract/src/contract/engine_error_code.rs"
GOOD: dict[str, str | None] = {
    "a": ":DeclaredAlternative",
    "alternativeFor": '"look"',
    "alternativeUse": '"catalogue"',
    "alternativeWhen": '"ended_with_fault"',
    "coversFault": '"ENGINE_UNAVAILABLE"',
    "alternativeEffect": '"read"',
    "alternativeLoss": '"fresh"',
    "asksPerson": "false",
    "alternativeOrder": "1",
    "alternativeDeclaredBy": '"workflow"',
    "alternativeVersion": '"1"',
}
SHORTCUT: dict[str, str | None] = {
    **{name: said for name, said in GOOD.items() if name != "coversFault"},
    "a": ":Shortcut",
    "alternativeWhen": None,
    "alternativeUse": None,
    "alternativeLoss": '"none"',
    "skipsStep": '"look"',
    "becauseResult": '"look"',
    "validWhile": '"same_input"',
}


def _text(name: str) -> str:
    return ontology.read(name).decode()


def _turtle(said: dict[str, str | None], codes: str = "") -> str:
    parts = [
        f"{'a' if name == 'a' else ':' + name} {value}"
        for name, value in said.items()
        if value is not None
    ]
    prefix = "@prefix : <https://knuckles-team.github.io/ontology/core#> .\n"
    way = ":way " + " ;\n  ".join(parts) + " .\n"
    return _text("orchestration-v1.ttl") + prefix + way + codes


def _messages(data: str) -> list[str]:
    client = SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        graph_name="__commons__",
        verified_context=request_context(),
    )
    try:
        report = client.rdf.validate_shacl(
            data_graph=data, shapes=_text("orchestration-v1.shapes.ttl")
        )
        return [str(result.message) for result in report.results]
    finally:
        client.close()


@pytest.mark.spec(ROW)
def test_the_declarations_of_the_engine_fit_their_shape() -> None:
    """Verifies MEDULLA-ORCH-VOCAB-R824: the shipped declarations are good ones."""
    assert _messages(_text("orchestration-v1.ttl")) == []
    assert _messages(_turtle(GOOD)) == []
    assert _messages(_turtle(SHORTCUT)) == []


@pytest.mark.spec("MEDULLA-ORCH-VOCAB-R824.1")
@pytest.mark.parametrize(
    ("change", "word"),
    [
        ({"alternativeWhen": '"refused"', "coversFault": None}, "closed list"),
        ({"alternativeWhen": None, "coversFault": None}, "names its condition"),
        ({"coversFault": None}, "names each fault code"),
        ({"coversFault": '"*"'}, "no wildcard"),
        ({"coversFault": '"SOURCE_.*"'}, "no wildcard"),
        ({"coversFault": '"ACCESS_DENIED"'}, "a refusal"),
        ({"coversFault": '"UQL_BUDGET_EXCEEDED"'}, "a refusal"),
        ({"coversFault": '"ENGINE_DEADLINE_EXCEEDED"'}, "a refusal"),
        ({"coversFault": '"INVALID_ARGUMENT"'}, "a wrong request"),
        ({"coversFault": '"A_NEW_WORD"'}, "unlisted code"),
        ({"alternativeWhen": '"not_found"'}, "only under ended_with_fault"),
        ({"alternativeEffect": '"write"'}, "a step that writes"),
        (
            {
                "alternativeEffect": '"write"',
                "alternativeWhen": '"timed_out"',
                "coversFault": None,
            },
            "a step that writes",
        ),
        ({"alternativeEffect": None}, "reads or writes"),
        ({"alternativeUse": None}, "no_result or complete"),
        ({"alternativeLoss": None}, "names its loss"),
        ({"alternativeLoss": '"none", "fresh"'}, "stands alone"),
        ({"alternativeLoss": '"less_isolated"'}, "product or an operator"),
        ({"alternativeDeclaredBy": '"model"'}, "who declared it"),
        ({"alternativeVersion": None}, "one version"),
        ({"asksPerson": None}, "a person is asked"),
    ],
)
def test_the_shape_refuses_each_wrong_declaration(
    change: dict[str, str | None], word: str
) -> None:
    """Verifies MEDULLA-ORCH-VOCAB-R824.1: one wrong statement is one refusal."""
    found = _messages(_turtle({**GOOD, **change}))
    assert any(word.lower() in message.lower() for message in found), found


def _entry(name: str, code: str, kind: str) -> str:
    return f':{name} a :FaultCode ; :faultCode "{code}" ; :faultKind "{kind}" .\n'


@pytest.mark.spec("MEDULLA-ORCH-VOCAB-R824.2")
def test_each_code_of_the_engine_is_listed_with_its_kind() -> None:
    """Verifies MEDULLA-ORCH-VOCAB-R824.2: the list equals the registry."""
    registry = Path(__file__).parents[2] / REGISTRY
    codes = re.findall(r'=> "([A-Z0-9_]+)"', registry.read_text())
    listed = re.findall(r':faultCode "([A-Z0-9_]+)"', _text("orchestration-v1.ttl"))
    assert codes
    assert sorted(listed) == sorted(codes)


@pytest.mark.spec("MEDULLA-ORCH-VOCAB-R824.2")
@pytest.mark.parametrize("kind", ["right", "approval", "person", "stop", "budget"])
def test_a_product_lists_its_codes_and_no_refusal_is_covered(kind: str) -> None:
    """Verifies MEDULLA-ORCH-VOCAB-R824.2: the kind decides, whatever the code says."""
    good = {**GOOD, "coversFault": '"SHOP_CLOSED"'}
    assert _messages(_turtle(good, _entry("one", "SHOP_CLOSED", "fault"))) == []
    refused = _messages(_turtle(good, _entry("one", "SHOP_CLOSED", kind)))
    assert any("a refusal" in message for message in refused), refused
    two = _entry("one", "SHOP_CLOSED", "fault") + _entry("two", "SHOP_CLOSED", kind)
    assert any("one kind" in message for message in _messages(_turtle(good, two)))


@pytest.mark.spec("MEDULLA-ORCH-VOCAB-R824.1")
@pytest.mark.parametrize(
    ("change", "word"),
    [
        ({"validWhile": None}, "names the rule"),
        ({"validWhile": '"always"'}, "names the rule"),
        ({"validWhile": '"not_older_than"'}, "longest age"),
        ({"becauseResult": None}, "names the result"),
        ({"skipsStep": None}, "leaves out"),
    ],
)
def test_the_shape_refuses_each_wrong_shortcut(
    change: dict[str, str | None], word: str
) -> None:
    """Verifies MEDULLA-ORCH-VOCAB-R824.1: a shortcut without its rule is refused."""
    found = _messages(_turtle({**SHORTCUT, **change}))
    assert any(word in message for message in found), found
