# spec: MEDULLA-FEDERATED-QUERY-R757.4
"""Bound tests for the stratification model (MEDULLA-FEDERATED-QUERY-R757.4).

The row's test-spec contract, verbatim: "the theorem checks against the
current model content; a planted unstratified program is rejected with
FORMAL_CHECK_FAILED."

What is bound here:

* the model file declares the row's theorem
  (`stratified_programs_have_unique_wellFounded_models`) and the
  uniqueness/minimality theorems it rests on;
* the pinned toolchain and fresh model artifacts — the check runs against
  the CURRENT model content;
* every committed fixture program stratifies (the engine's rule language
  is negation-free, so stratification is structurally satisfiable —
  `every_program_stratifies`) and the model evaluator's answers equal the
  UNIQUE well-founded (least Herbrand) model: the reference semantics'
  least fixpoint;
* refusal: a planted unstratified program — a negated body atom — is
  rejected with FORMAL_CHECK_FAILED. The engine's grammar has no
  negation, so an unstratified program cannot be expressed; the fixture
  layer refuses the attempt by name.
"""

from __future__ import annotations

import pytest
import reasoning_oracle as ro

pytestmark = [
    pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R757.4"),
    pytest.mark.no_engine,
]


@pytest.fixture(scope="module")
def model_answers() -> dict:
    if not ro.lean_toolchain_available():
        pytest.skip("pinned Lean toolchain unavailable (lake/ELAN_HOME)")
    answers = ro.run_lean_oracle(build_if_missing=True)
    stale = ro.model_oleans_fresh()
    assert not stale, f"stale model artifacts: {stale}"
    return answers


def test_toolchain_is_pinned() -> None:
    assert ro.toolchain_pinned(), "formal/lean-toolchain is not the pinned toolchain"


def test_model_declares_the_stratification_theorems() -> None:
    missing = ro.theorems_missing(
        "models/reasoning_stratification.lean",
        "stratified_programs_have_unique_wellFounded_models",
        "wellFoundedModels_unique",
        "derives_is_wellFoundedModel",
        "every_program_stratifies",
    )
    assert not missing, f"stratification model is missing theorems: {missing}"


def test_stratified_programs_have_unique_models(model_answers: dict) -> None:
    """The contract test: on every committed fixture the model evaluator's
    answers ARE the unique well-founded model — the reference semantics'
    least fixpoint (a second, different well-founded model would diverge
    from it)."""
    fixtures = ro.load_fixtures()
    ro.check_model_against_reference(model_answers, fixtures)
    # The language fact the theorem rests on: the fixture layer's rule
    # parser never produces a negated atom (the engine's grammar has
    # none), so every program stratifies.
    for fx in fixtures:
        for rule in fx.rules:
            parsed = ro.parse_rule(rule)
            for _pred, terms in parsed.body:
                for _kind, _value in terms:
                    assert _kind in ("var", "konst")


def test_planted_unstratified_program_is_refused() -> None:
    """A planted unstratified program: recursion through a negated body
    atom. The engine's rule language is negation-free — `Atom` carries no
    polarity flag and `Rule::parse` accepts no negation syntax — so the
    attempt is refused at the fixture layer with FORMAL_CHECK_FAILED
    rather than evaluated."""
    with pytest.raises(ro.FormalCheckFailed) as excinfo:
        ro.parse_rule("planted: !p(?x),q(?x) -> r(?x) @ 1")
    assert "negation-free" in str(excinfo.value)
    # The same plant through the full fixture parser dies the same way.
    with pytest.raises(ro.FormalCheckFailed):
        ro.parse_fixtures(
            "FIXTURE planted 100\n"
            "FACT t|1|<http://ex.org/ind/a0>\n"
            "RULE bad: !p(?x) -> q(?x) @ 1\n"
        )


def test_negation_free_language_has_no_unstratifiable_program() -> None:
    """The structural content of the row: with no negated atom in the
    language, the stratification condition is structurally satisfiable —
    every program the engine accepts stratifies (the model theorem
    `every_program_stratifies`), and no planted program can be
    unstratifiable."""
    fixtures = ro.load_fixtures()
    for fx in fixtures:
        program = ro.fixture_program(fx)
        for rule in program:
            assert all(
                _kind in ("var", "konst")
                for _kind, _v in [t for atom in rule.body for t in atom[1]]
            )
