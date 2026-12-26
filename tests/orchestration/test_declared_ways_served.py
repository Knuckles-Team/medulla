"""The shape decides what may be declared as another way, and the engine checks it.

Each case changes one statement of a good declaration. The engine reads the published
vocabulary and shapes, so the harness and the engine refuse the same declarations.
"""

from __future__ import annotations

import os

import pytest
from conftest import request_context

from medulla import ontology
from medulla.client import SyncMedullaClient

ROW = "MEDULLA-ORCH-VOCAB-R824"
GOOD: dict[str, str | None] = {
    "a": ":DeclaredAlternative",
    "alternativeFor": '"look"',
    "alternativeUse": '"catalogue"',
    "alternativeWhen": '"ended_with_fault"',
    "coversFault": '"SOURCE_BROKEN"',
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


def _turtle(said: dict[str, str | None]) -> str:
    parts = [
        f"{'a' if name == 'a' else ':' + name} {value}"
        for name, value in said.items()
        if value is not None
    ]
    prefix = "@prefix : <https://knuckles-team.github.io/ontology/core#> .\n"
    return prefix + ":way " + " ;\n  ".join(parts) + " .\n"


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
        ({"coversFault": '"PERMISSION_DENIED"'}, "never covered"),
        ({"coversFault": '"APPROVAL_REQUIRED"'}, "never covered"),
        ({"coversFault": '"RUN_STOPPED"'}, "never covered"),
        ({"coversFault": '"PROGRAM_CALLS_SPENT"'}, "never covered"),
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
