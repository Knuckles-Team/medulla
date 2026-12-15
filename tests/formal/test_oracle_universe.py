# spec: MEDULLA-FEDERATED-QUERY-R757.3
# spec: MEDULLA-FEDERATED-QUERY-R757.5
# spec: MEDULLA-FEDERATED-QUERY-R757.7
"""Bound tests for the widened differential-oracle universe (the R757
oracle rows' stated input contract, under the R001.5 discipline).

The oracle's universe is stated, not incidental:

* 200 seeded generated programs (seed 20261213) — the seeded stratified
  domain;
* the exhaustive small domain: EVERY ground-fact subset of the tiny
  vocabulary's six atoms under the fixed six-rule program (2^6 = 64
  fixtures), and EVERY non-empty rule program of at most three rules from
  the six-rule pool over the fixed fact base (41 fixtures) — every
  program up to the stated size over the tiny vocabulary;
* the handcrafted surfaces and the owl-mode built-in-rule fixture.

What is bound here:

* the committed fixture file IS that universe (counts and names pinned,
  regeneration-stable — a dropped fixture is detected before any check);
* the exhaustive family is TTL-faithful (IRI predicates and arguments,
  confidence 1) — the served entry point's binding vehicle; the served
  universe is never empty;
* every exhaustive fixture saturates: the reference semantics reaches
  its least fixpoint within the declared cap (the planted non-terminating
  program is refused elsewhere, R757.5);
* the comparison's teeth: a planted served-answer divergence — the exact
  defect the served binding exists to catch — is refused with
  FORMAL_ORACLE_MISMATCH, and the refusal names the fixture.
"""

from __future__ import annotations

import pytest
import reasoning_oracle as ro

pytestmark = [
    pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R757.3"),
    pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R757.5"),
    pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R757.7"),
    pytest.mark.no_engine,
]

_SEED_COUNT = 200
_EXH_FACTS = 64
_EXH_PROGS = 41


def test_universe_is_the_stated_set() -> None:
    """The committed file is exactly the stated universe: 200 seeded
    generated programs + 64 exhaustive fact subsets + 41 exhaustive
    programs + the handcrafted and owl-mode fixtures."""
    fixtures = ro.load_fixtures()
    names = [fx.name for fx in fixtures]
    assert len(names) == len(set(names)), "duplicate fixture name"
    gen = [n for n in names if n.startswith("gen_")]
    exh_facts = [n for n in names if n.startswith("exh_facts_")]
    exh_prog = [n for n in names if n.startswith("exh_prog_")]
    hand = [n for n in names if n.startswith("hand_")]
    assert len(gen) == _SEED_COUNT, gen
    assert len(exh_facts) == _EXH_FACTS, exh_facts
    assert len(exh_prog) == _EXH_PROGS, exh_prog
    assert len(hand) == 7, hand
    assert "owl_rl_full" in names, names
    # The exhaustive families are complete over their stated domains:
    # one fixture per 6-bit fact subset mask, one per pool combination.
    assert exh_facts == [f"exh_facts_{mask:02d}" for mask in range(_EXH_FACTS)]
    assert exh_prog == [f"exh_prog_{idx:02d}" for idx in range(_EXH_PROGS)]


def test_exhaustive_family_is_ttl_faithful() -> None:
    """The served binding's vehicle: every exhaustive fixture round-trips
    through Turtle without losing identity or confidence — IRI predicates
    and arguments, confidence 1, IRI rule predicates (the Rust harness's
    faithfulness filter, mirrored here so the served universe is declared
    and never empty)."""
    for fx in ro.load_fixtures():
        if not (fx.name.startswith("exh_facts_") or fx.name.startswith("exh_prog_")):
            continue
        assert fx.tbox is None, fx.name
        for fact in fx.facts:
            assert fact.pred.startswith("<") and fact.pred.endswith(">"), fx.name
            assert fact.conf == 1, fx.name
            for arg in fact.args:
                assert arg.startswith("<") and arg.endswith(">"), fx.name
        for rule in fx.rules:
            prule = ro.parse_rule(rule)
            for atom in (*prule.body, *prule.head):
                pred = atom[0]
                assert pred.startswith("<") and pred.endswith(">"), fx.name


def test_every_exhaustive_fixture_saturates() -> None:
    """The reference semantics reaches the least fixpoint on every
    exhaustive fixture within the declared round cap — the widened
    domain adds no non-terminating program (a planted one would raise
    FORMAL_CHECK_FAILED from `reference_atoms`)."""
    for fx in ro.load_fixtures():
        if fx.name.startswith("exh_"):
            ro.reference_atoms(fx)


def test_planted_exhaustive_answer_claim_is_refused() -> None:
    """The planted-error self-check holds over the widened domain: an
    extra atom claimed for an exhaustive fixture is refused with
    FORMAL_CHECK_FAILED."""
    fixtures = {fx.name: fx for fx in ro.load_fixtures()}
    fx = fixtures["exh_prog_00"]
    reference = ro.reference_atoms(fx)
    planted = set(reference) | {
        ("<http://ex.org/prop/ghost>", ("<http://ex.org/ind/a0>",))
    }
    with pytest.raises(ro.FormalCheckFailed):
        ro.check_claimed_answers(fx, planted)
    ro.check_claimed_answers(fx, reference)


def _rust_answer(name: str, *, served_conf: float) -> dict:
    """A minimal fabricated engine-answer file: one kernel entry plus one
    served entry for the fixture, the served fact's confidence planted at
    `served_conf` instead of the model's."""
    return {
        "fixtures": [
            {
                "name": name,
                "facts": [["<http://ex.org/prop/p>", ["<http://ex.org/ind/a0>"], 1.0]],
                "derived": [["<http://ex.org/prop/p>", ["<http://ex.org/ind/a0>"]]],
                "steps": 1,
                "rules_fired": 1,
                "complete": True,
                "served": {
                    "facts": [
                        [
                            "<http://ex.org/prop/p>",
                            ["<http://ex.org/ind/a0>"],
                            served_conf,
                        ]
                    ],
                    "derived": [["<http://ex.org/prop/p>", ["<http://ex.org/ind/a0>"]]],
                    "steps": 1,
                    "rules_fired": 1,
                    "complete": True,
                },
            }
        ]
    }


def test_planted_served_divergence_is_refused() -> None:
    """The comparison's teeth on the served binding: a served answer that
    disagrees with the model's (the defect the binding exists to catch)
    is refused with FORMAL_ORACLE_MISMATCH naming the fixture — and a
    served-universe-free answer file is refused too (the empty universe
    must fail, not pass vacuously)."""
    model = {
        "fixtures": [
            {
                "name": "exh_prog_00",
                "facts": [["<http://ex.org/prop/p>", ["<http://ex.org/ind/a0>"], 1.0]],
                "derived": [["<http://ex.org/prop/p>", ["<http://ex.org/ind/a0>"]]],
                "steps": 1,
                "rules_fired": 1,
                "complete": True,
            }
        ]
    }
    # An agreeing served answer passes.
    ro.compare_answers(model, _rust_answer("exh_prog_00", served_conf=1.0))
    # A divergent served confidence is refused, naming the fixture.
    with pytest.raises(ro.OracleMismatch) as excinfo:
        ro.compare_answers(model, _rust_answer("exh_prog_00", served_conf=0.5))
    assert ro.FORMAL_ORACLE_MISMATCH == ro.OracleMismatch.code
    assert "exh_prog_00" in str(excinfo.value)
    # A fabricated answer file with no served entry at all is refused:
    # the served binding would be vacuous.
    no_served = {
        "fixtures": [
            {
                "name": "exh_prog_00",
                "facts": [["<http://ex.org/prop/p>", ["<http://ex.org/ind/a0>"], 1.0]],
                "derived": [],
                "steps": 1,
                "rules_fired": 1,
                "complete": True,
            }
        ]
    }
    with pytest.raises(ro.OracleMismatch):
        ro.compare_answers(model, no_served)
