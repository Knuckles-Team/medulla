#!/usr/bin/env python3
"""MEDULLA-FEDERATED-QUERY-R757.3/.5/.7: the differential oracle for the
rule-language models.

Binds the hand-written Lean model evaluator
(`formal/models/reasoning_*.lean`, run under the pinned toolchain via
`formal/oracle/run_oracle.lean`) to the REAL Rust reasoner
(`crates/medulla-reasoner-datalog`: `rules::reason_facts` over
`engine.rs` / `syntax.rs` / `builtins.rs` / `owl_rules.rs`, AND the
served entry point `rules::run_rule_reasoning` — the pure core of the
`RunRules` server op — over the same fixtures), under the
differential-oracle discipline of MEDULLA-FORMAL-VERIFICATION-R001.5: for
generated inputs the engine answer and the model answer must agree,
exactly. This is a discrete kernel: every fixture confidence is dyadic,
where the engine's `f64` arithmetic is exact (the model's declared numeric
boundaries in `reasoning_language.lean` name the fixture domain).

The fixture set is the stated universe: 200 seeded generated programs,
the exhaustive small domain (every ground-fact subset of a tiny
vocabulary under a fixed program, plus every rule program up to size 3
over a fixed fact base — see `_exhaustive_fixtures`), the handcrafted
programs, and the owl-mode built-in-rule fixture. The exhaustive family
is also the served binding's vehicle: its facts are IRIs at confidence 1,
so they round-trip through Turtle into `run_rule_reasoning` without
losing identity; the Rust harness filters every other fixture out of the
served comparison and says so in the answer file.

Fixture format (line-based, committed at
`formal/oracle/fixtures/oracle_fixtures.txt`, generated deterministically
by `generate` below — the bound tests regenerate and byte-compare):

    FIXTURE <name> <max_steps>          start a fixture (engine budget)
    FACT <pred>|<conf>|<arg1>,<arg2>    a ground fact (exact decimal conf)
    RULE <rule text>                    a rule in the engine's own surface
                                         syntax (`name: body -> head @conf`)
    SUBCLASS <conf>|<lhs1>,<lhs2>|<rhs> owl-mode TBox lines (named classes)
    SUBPROP <conf>|<sub>|<sup>|<label>
    DOMAIN <role>|<class>
    RANGE <role>|<class>
    SYMMETRIC <role>
    INVERSE <p1>|<p2>
    CHAIN <conf>|<r1>|<r2>|<sup>|<label>

A fixture is rules-mode (RULE lines, empty ontology) or owl-mode (TBox
lines, empty custom set): the Rust side builds the `Ontology` and lets the
engine materialise its own `builtin_rules`; the Lean side materialises the
same rules from the same spec lines (the oracle binds that materialisation
mirror too). `owl:sameAs` heads and functional/inverse-functional roles
are outside the modelled language and are never generated; a fixture that
carries one is refused.

The Python reference semantics (`reference_atoms`) is an independent
brute-force least-fixpoint saturation — the reference semantics the R757
theorems talk about. The bound tests use it to check the model answers and
to refuse planted divergent answers with FORMAL_CHECK_FAILED.

Refusal codes: FORMAL_CHECK_FAILED (a bound check refuses a planted or
stale input), FORMAL_ORACLE_MISMATCH (the engine and the model disagree —
the offending fixture is named).

CLI:
    reasoning_oracle.py generate [--write] [--seed N] [--count N]
    reasoning_oracle.py check            determinism + model vs reference
    reasoning_oracle.py compare --rust PATH   model vs Rust answers
    reasoning_oracle.py time             model run, wall clock printed
"""

from __future__ import annotations

import argparse
import json
import os
import random
import re
import shutil
import subprocess
import sys
import time
from collections.abc import Iterator, Sequence
from dataclasses import dataclass
from fractions import Fraction
from itertools import combinations
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[1]
FORMAL_DIR = ROOT / "formal"
FIXTURES_PATH = FORMAL_DIR / "oracle" / "fixtures" / "oracle_fixtures.txt"
TOOLCHAIN_PIN = "leanprover/lean4:v4.37.0-rc2"

# The engine's default fixpoint bound (`knob reasoning.rule_max_steps`,
# MEDULLA-FEDERATED-QUERY-R608.2): the Rust oracle runs `reason_facts`,
# which uses this bound; every fixture carries it explicitly.
DEFAULT_RULE_MAX_STEPS = 100_000

# Declared saturation cap for the reference checker. Every oracle fixture
# converges in a handful of rounds; a program that has not saturated within
# its cap is non-terminating in spirit and its termination claim is
# refused (the model theorems own the honest `complete = false` report).
ROUND_CAP = 10_000

FORMAL_CHECK_FAILED = "FORMAL_CHECK_FAILED"
FORMAL_ORACLE_MISMATCH = "FORMAL_ORACLE_MISMATCH"

SWRLB_NS = "http://www.w3.org/2003/11/swrlb#"

# The engine's `owl:sameAs` predicate ids (mirror of `is_same_as`): a head
# atom with one of these is a union-find operation, not a fact — outside
# the modelled language, refused by name.
SAME_AS_PREDS = frozenset(
    {"http://www.w3.org/2002/07/owl#sameAs", "sameAs", "owl:sameAs"}
)

# The fixture term grammar: signed integers and fixed-point decimals only
# (the model's `parseNum` domain). Tokens the engine's `f64` parser would
# ALSO accept in a wider form (exponents, `inf`, `nan`, `5.`, `.5`) are
# refused, so the two sides never diverge on the number grammar.
_FIXTURE_NUMBER = re.compile(r"^[+-]?([0-9]+|[0-9]+\.[0-9]+)$")
_WIDE_NUMBER = re.compile(r"^[+-]?(\d+\.?\d*|\.\d+)([eE][+-]?\d+)?$")
_WIDE_SPECIALS = frozenset({"inf", "infinity", "nan"})


class FormalCheckFailed(Exception):
    """A bound check refuses: planted bad input, or a claim that does not
    hold against the current model content."""

    code = FORMAL_CHECK_FAILED


class OracleMismatch(Exception):
    """The engine answer and the model answer disagree on a fixture."""

    code = FORMAL_ORACLE_MISMATCH


# ── Numbers: exact rendering (mirror of the model's `fmtNum`) ────────────────


def fmt_number(value: Fraction) -> str:
    """Exact decimal rendering: integral values as plain integers, other
    values in fixed-point form; a non-terminating decimal is refused (the
    declared numeric boundary)."""
    if value.denominator == 1:
        return str(value.numerator)
    den = value.denominator
    e2 = 0
    e5 = 0
    while den % 2 == 0:
        den //= 2
        e2 += 1
    while den % 5 == 0:
        den //= 5
        e5 += 1
    if den != 1:
        raise FormalCheckFailed(
            f"non-terminating decimal {value} (declared numeric boundary)"
        )
    k = max(e2, e5)
    digits = abs(value.numerator) * 10**k // value.denominator
    body = _render_digits(digits, k)
    return ("-" if value.numerator < 0 else "") + body


def _render_digits(n: int, k: int) -> str:
    s = str(n)
    if k == 0:
        return s
    if len(s) >= k + 1:
        return s[: len(s) - k] + "." + s[len(s) - k :]
    return "0" * (k + 1 - len(s)) + "." + s


def parse_conf(text: str) -> Fraction:
    """An exact decimal confidence in [0, 1] with a dyadic denominator
    (where the engine's f64 arithmetic is exact)."""
    try:
        value = Fraction(text)
    except (ValueError, ZeroDivisionError) as exc:
        raise FormalCheckFailed(f"confidence {text!r} is not a decimal") from exc
    if not (0 <= value <= 1):
        raise FormalCheckFailed(f"confidence {text!r} outside [0, 1]")
    denom = value.denominator
    if denom & (denom - 1):
        raise FormalCheckFailed(
            f"confidence {text!r} is not dyadic (f64 exactness boundary)"
        )
    return value


# ── The rule subset: parse mirrors (fixture layer) ───────────────────────────

RTerm = tuple[str, str]  # (kind: "var"|"konst", value)
PAtom = tuple[str, tuple[RTerm, ...]]


@dataclass(frozen=True)
class PRule:
    name: str
    body: tuple[PAtom, ...]
    head: tuple[PAtom, ...]
    conf: Fraction


def _reject_wide_number(t: str) -> None:
    low = t.lower().lstrip("+-")
    if low in _WIDE_SPECIALS:
        raise FormalCheckFailed(f"term {t!r} outside the fixture number grammar")
    if _WIDE_NUMBER.match(t) and not _FIXTURE_NUMBER.match(t):
        raise FormalCheckFailed(f"term {t!r} outside the fixture number grammar")


def parse_term(t: str) -> RTerm:
    """Mirror of `syntax.rs` `parse_term` over the fixture grammar:
    `?x` or a bare identifier is a variable; `<iri>`, `"literal"` and a
    fixture-domain numeric are constants."""
    t = t.strip()
    if not t:
        raise FormalCheckFailed("empty term")
    if t.startswith("?"):
        return ("var", t[1:])
    if t.startswith("<") and t.endswith(">"):
        return ("konst", t)
    if t.startswith('"'):
        return ("konst", t.strip('"'))
    if _FIXTURE_NUMBER.match(t):
        return ("konst", t)
    _reject_wide_number(t)
    return ("var", t)


def parse_atom(src: str) -> PAtom:
    """Mirror of `syntax.rs` `parse_atom`: `pred(t1, t2, …)`. The engine's
    grammar has NO negation (no polarity flag on `Atom`, no negation
    syntax in `Rule::parse`); a planted negated body atom is refused by
    name — an unstratified program cannot be expressed in this language
    (MEDULLA-FEDERATED-QUERY-R757.4)."""
    src = src.strip()
    if src.startswith("!"):
        raise FormalCheckFailed(
            f"negated body atom {src!r}: the rule language is negation-free "
            "(no stratification hazard exists; refused by name)"
        )
    open_paren = src.find("(")
    if open_paren < 0:
        raise FormalCheckFailed(f"atom missing '(': {src!r}")
    if not src.endswith(")"):
        raise FormalCheckFailed(f"atom missing ')': {src!r}")
    pred = src[:open_paren].strip()
    inner = src[open_paren + 1 : len(src) - 1]
    args = tuple(parse_term(a) for a in inner.split(","))
    if not args:
        raise FormalCheckFailed(f"atom has no arguments: {src!r}")
    return pred, args


def parse_atom_list(src: str) -> tuple[PAtom, ...]:
    """Mirror of `syntax.rs` `parse_atom_list` over the fixture subset:
    top-level `,` separators only (the engine also accepts `^`, `&`,
    `∧`; fixtures never use them, and the Lean driver mirrors the same
    declared subset)."""
    atoms: list[PAtom] = []
    depth = 0
    cur: list[str] = []
    for ch in src:
        if ch == "(":
            depth += 1
            cur.append(ch)
        elif ch == ")":
            depth -= 1
            cur.append(ch)
        elif ch == "," and depth == 0:
            if "".join(cur).strip():
                atoms.append(parse_atom("".join(cur).strip()))
            cur = []
        else:
            cur.append(ch)
    if "".join(cur).strip():
        atoms.append(parse_atom("".join(cur).strip()))
    return tuple(atoms)


def parse_rule(src: str) -> PRule:
    """Mirror of `syntax.rs` `Rule::parse` over the fixture subset:
    trailing `@conf`, leading `name:`, the `->` implication, and the
    range-restriction safety check (an unsafe head variable is refused —
    the engine's own refusal, mirrored here so a planted unsound rule dies
    at the fixture layer with FORMAL_CHECK_FAILED)."""
    s = src.strip()
    if not s:
        raise FormalCheckFailed("empty rule")
    conf = Fraction(1)
    at = s.rfind("@")
    if at >= 0:
        tail = s[at + 1 :].strip()
        if _FIXTURE_NUMBER.match(tail):
            conf = parse_conf(tail)
            s = s[:at].strip()
    name = ""
    colon = s.find(":")
    if colon >= 0 and not s[colon:].startswith(":-"):
        head_part = s[:colon]
        if "(" not in head_part and "<" not in head_part and head_part.strip():
            name = head_part.strip()
            s = s[colon + 1 :].strip()
    arrow = s.find("->")
    if arrow < 0:
        raise FormalCheckFailed(f"rule has no implication (->): {src!r}")
    body = parse_atom_list(s[:arrow].strip())
    head = parse_atom_list(s[arrow + 2 :].strip())
    if not head:
        raise FormalCheckFailed(f"rule has no head: {src!r}")
    if not name:
        first = head[0][0]
        name = f"rule:{first.lstrip('<').rstrip('>')}"
    _check_range_restricted(body, head, src)
    return PRule(name, body, head, conf)


def _check_range_restricted(
    body: Sequence[PAtom], head: Sequence[PAtom], src: str
) -> None:
    """Mirror of `syntax.rs` `check_range_restricted` (the engine's parser
    refusal for an unsafe head variable)."""
    body_vars = {value for atom in body for (_kind, value) in atom[1] if _kind == "var"}
    for h in head:
        for kind, value in h[1]:
            if kind == "var" and value not in body_vars:
                raise FormalCheckFailed(
                    f"unsafe rule: head var ?{value} not in body: {src!r}"
                )


def check_program_in_language(prules: Sequence[PRule]) -> None:
    """The model's structural refusal (mirror of `programInLanguage`): a
    `owl:sameAs` head is a union-find operation, not a fact."""
    for rule in prules:
        for pred, _terms in rule.head:
            if pred in SAME_AS_PREDS:
                raise FormalCheckFailed(
                    f"owl:sameAs head in rule {rule.name!r}: outside the "
                    "modelled language"
                )


# ── The owl built-in rule materialisation (mirror of `owl_rules.rs`) ─────────


@dataclass(frozen=True)
class TBoxSpec:
    gcis: tuple[tuple[Fraction, tuple[str, ...], str], ...]
    sub_roles: tuple[tuple[Fraction, str, str, str], ...]
    domains: tuple[tuple[str, str], ...]
    ranges: tuple[tuple[str, str], ...]
    symmetric: tuple[str, ...]
    inverses: tuple[tuple[str, str], ...]
    chains: tuple[tuple[Fraction, str, str, str, str], ...]


def _v(name: str) -> RTerm:
    return ("var", name)


def materialize_tbox(tbox: TBoxSpec) -> tuple[PRule, ...]:
    """Mirror of `owl_rules.rs` `builtin_rules` over the fixture subset
    (subclass, subprop, domain, range, symmetric, inverse, 2-chains;
    functional / inverse-functional produce `owl:sameAs` heads and are
    outside the modelled language, so the spec never carries them). Rule
    order and the `builtin:<prefix>:<n>` names follow the engine exactly —
    the order is what the step accounting counts."""
    rules: list[PRule] = []
    counter = [0]

    def named(prefix: str) -> str:
        counter[0] += 1
        return f"builtin:{prefix}:{counter[0]}"

    one = Fraction(1)
    xy = (_v("x"), _v("y"))
    for conf, lhs, rhs in tbox.gcis:
        body = tuple((cls, (_v("x"),)) for cls in lhs)
        if body:
            rules.append(PRule(named("subclass"), body, ((rhs, (_v("x"),)),), conf))
    for conf, sub, sup, _label in tbox.sub_roles:
        rules.append(PRule(named("subprop"), ((sub, xy),), ((sup, xy),), conf))
    for role, cls in tbox.domains:
        rules.append(PRule(named("domain"), ((role, xy),), ((cls, (_v("x"),)),), one))
    for role, cls in tbox.ranges:
        rules.append(PRule(named("range"), ((role, xy),), ((cls, (_v("y"),)),), one))
    for role in tbox.symmetric:
        rules.append(
            PRule(named("symmetric"), ((role, xy),), ((role, (_v("y"), _v("x"))),), one)
        )
    for p1, p2 in tbox.inverses:
        rules.append(
            PRule(named("inverse"), ((p1, xy),), ((p2, (_v("y"), _v("x"))),), one)
        )
        rules.append(
            PRule(named("inverse"), ((p2, xy),), ((p1, (_v("y"), _v("x"))),), one)
        )
    for conf, r1, r2, sup, _label in tbox.chains:
        if len((r1, r2)) != 2:
            raise FormalCheckFailed("chains outside the fixture subset")
        rules.append(
            PRule(
                named("chain"),
                ((r1, (_v("x"), _v("y"))), (r2, (_v("y"), _v("z")))),
                ((sup, (_v("x"), _v("z"))),),
                conf,
            )
        )
    check_program_in_language(rules)
    return tuple(rules)


# ── Fixture file parsing + emission ──────────────────────────────────────────


@dataclass(frozen=True)
class Fact:
    pred: str
    args: tuple[str, ...]
    conf: Fraction


@dataclass(frozen=True)
class Fixture:
    name: str
    max_steps: int
    facts: tuple[Fact, ...]
    rules: tuple[str, ...]
    tbox: TBoxSpec | None  # None = rules-mode; a spec = owl-mode


def _split_fields(line: str, kind: str, n: int) -> list[str]:
    fields = line.split("|")
    if len(fields) != n:
        raise FormalCheckFailed(
            f"{kind} line has {len(fields)} pipe-fields, expected {n}: {line!r}"
        )
    for field in fields:
        if not field:
            raise FormalCheckFailed(f"empty field in {kind} line: {line!r}")
    return fields


def parse_fixtures(text: str) -> tuple[Fixture, ...]:
    fixtures: list[Fixture] = []
    facts: list[Fact] = []
    rules: list[str] = []
    tbox: dict[str, list[Any]] = {
        "gcis": [],
        "sub_roles": [],
        "domains": [],
        "ranges": [],
        "symmetric": [],
        "inverses": [],
        "chains": [],
    }
    owl = False
    name = ""
    max_steps = 0
    started = False

    def close() -> None:
        if not started:
            return
        if not facts and not rules and not owl:
            raise FormalCheckFailed(f"fixture {name} is empty")
        fixtures.append(
            Fixture(
                name,
                max_steps,
                tuple(facts),
                tuple(rules),
                TBoxSpec(
                    tuple(tbox["gcis"]),
                    tuple(tbox["sub_roles"]),
                    tuple(tbox["domains"]),
                    tuple(tbox["ranges"]),
                    tuple(tbox["symmetric"]),
                    tuple(tbox["inverses"]),
                    tuple(tbox["chains"]),
                )
                if owl
                else None,
            )
        )

    for lineno, raw in enumerate(text.splitlines(), start=1):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        keyword, _, rest = line.partition(" ")
        if keyword == "FIXTURE":
            close()
            parts = rest.split(" ", 1)
            if len(parts) != 2:
                raise FormalCheckFailed(
                    f"FIXTURE line needs name and max_steps: {rest!r}"
                )
            name, max_steps_text = parts
            if not re.match(r"^[a-z0-9_]+$", name):
                raise FormalCheckFailed(f"bad fixture name {name!r}")
            if not max_steps_text.isdigit() or int(max_steps_text) <= 0:
                raise FormalCheckFailed(f"bad max_steps {max_steps_text!r}")
            max_steps = int(max_steps_text)
            facts = []
            rules = []
            owl = False
            started = True
        elif keyword == "FACT":
            fields = _split_fields(rest, "FACT", 3)
            pred, conf_text, args_text = fields
            if "," in pred or "|" in pred:
                raise FormalCheckFailed(f"bad fact predicate {pred!r}")
            args = tuple(args_text.split(",")) if args_text else ()
            for arg in args:
                if not arg or "," in arg:
                    raise FormalCheckFailed(f"bad fact argument in {rest!r}")
            if not started:
                raise FormalCheckFailed(f"line {lineno}: FACT before FIXTURE")
            facts.append(Fact(pred, args, parse_conf(conf_text)))
        elif keyword == "RULE":
            if not started:
                raise FormalCheckFailed(f"line {lineno}: RULE before FIXTURE")
            if not rest.strip():
                raise FormalCheckFailed(f"line {lineno}: empty RULE line")
            rules.append(rest)
        elif keyword in (
            "SUBCLASS",
            "SUBPROP",
            "DOMAIN",
            "RANGE",
            "SYMMETRIC",
            "INVERSE",
            "CHAIN",
        ):
            if not started:
                raise FormalCheckFailed(f"line {lineno}: {keyword} before FIXTURE")
            owl = True
            _owl_line(tbox, keyword, rest)
        else:
            raise FormalCheckFailed(f"line {lineno}: unknown keyword {keyword!r}")
    close()
    if not fixtures:
        raise FormalCheckFailed("fixture file holds no fixtures")
    for fixture in fixtures:
        prules = tuple(parse_rule(r) for r in fixture.rules)
        check_program_in_language(prules)
    return tuple(fixtures)


def _owl_line(tbox: dict[str, list[Any]], keyword: str, rest: str) -> None:
    if keyword == "SUBCLASS":
        fields = _split_fields(rest, "SUBCLASS", 3)
        lhs = tuple(fields[1].split(","))
        for cls in (*lhs, fields[2]):
            if not cls or "<" not in cls:
                raise FormalCheckFailed(f"SUBCLASS class {cls!r} is not an IRI")
        tbox["gcis"].append((parse_conf(fields[0]), lhs, fields[2]))
    elif keyword == "SUBPROP":
        fields = _split_fields(rest, "SUBPROP", 4)
        tbox["sub_roles"].append(
            (parse_conf(fields[0]), fields[1], fields[2], fields[3])
        )
    elif keyword == "DOMAIN":
        fields = _split_fields(rest, "DOMAIN", 2)
        tbox["domains"].append((fields[0], fields[1]))
    elif keyword == "RANGE":
        fields = _split_fields(rest, "RANGE", 2)
        tbox["ranges"].append((fields[0], fields[1]))
    elif keyword == "SYMMETRIC":
        if "|" in rest or not rest:
            raise FormalCheckFailed(f"bad SYMMETRIC line: {rest!r}")
        tbox["symmetric"].append(rest)
    elif keyword == "INVERSE":
        fields = _split_fields(rest, "INVERSE", 2)
        tbox["inverses"].append((fields[0], fields[1]))
    elif keyword == "CHAIN":
        fields = _split_fields(rest, "CHAIN", 5)
        tbox["chains"].append(
            (parse_conf(fields[0]), fields[1], fields[2], fields[3], fields[4])
        )


def emit_fixtures(fixtures: Sequence[Fixture]) -> str:
    """The byte-stable serialization of the fixture file."""
    lines = [
        "# medulla reasoning differential-oracle fixtures, format v1.",
        "# GENERATED FILE - regenerate with:",
        "#   python3 scripts/reasoning_oracle.py generate --write",
        "# Both oracle sides consume these lines; the bound tests regenerate",
        "# and byte-compare. Do not edit by hand.",
        "",
    ]
    for fx in fixtures:
        lines.append(f"FIXTURE {fx.name} {fx.max_steps}")
        for fact in fx.facts:
            args = ",".join(fact.args)
            lines.append(f"FACT {fact.pred}|{fmt_number(fact.conf)}|{args}")
        for rule in fx.rules:
            lines.append(f"RULE {rule}")
        if fx.tbox is not None:
            for conf, lhs, rhs in fx.tbox.gcis:
                lines.append(f"SUBCLASS {fmt_number(conf)}|{','.join(lhs)}|{rhs}")
            for conf, sub, sup, label in fx.tbox.sub_roles:
                lines.append(f"SUBPROP {fmt_number(conf)}|{sub}|{sup}|{label}")
            for role, cls in fx.tbox.domains:
                lines.append(f"DOMAIN {role}|{cls}")
            for role, cls in fx.tbox.ranges:
                lines.append(f"RANGE {role}|{cls}")
            for role in fx.tbox.symmetric:
                lines.append(f"SYMMETRIC {role}")
            for p1, p2 in fx.tbox.inverses:
                lines.append(f"INVERSE {p1}|{p2}")
            for conf, r1, r2, sup, label in fx.tbox.chains:
                lines.append(f"CHAIN {fmt_number(conf)}|{r1}|{r2}|{sup}|{label}")
        lines.append("")
    return "\n".join(lines)


def load_fixtures(path: Path = FIXTURES_PATH) -> tuple[Fixture, ...]:
    return parse_fixtures(path.read_text())


def regeneration_matches(seed: int = 20261213, count: int = 200) -> bool:
    """The committed fixture file is exactly what `generate` produces."""
    return FIXTURES_PATH.read_text() == emit_fixtures(generate(seed, count))


# ── Model-content binding (MEDULLA-FORMAL-VERIFICATION-R001.1) ───────────────
#
# A row's theorem "checks against the current model content": the check is
# only valid when the built artifacts are newer than every model source
# (a rule change stales the verdict), under the pinned toolchain.

MODEL_SOURCES = (
    "models/reasoning_language.lean",
    "models/reasoning_soundness.lean",
    "models/reasoning_stratification.lean",
    "models/reasoning_fixpoint.lean",
    "models/reasoning_equivalence.lean",
    "reasoning.lean",
    "models/query_rewrites.lean",
    "models/query_translation.lean",
    "queries.lean",
    "models/incremental_views.lean",
    "incremental.lean",
    "models/wire_round_trip.lean",
    "wire.lean",
    "models/schema_evolution.lean",
    "models/shape_validation.lean",
    "models.lean",
)


def toolchain_pinned() -> bool:
    """The formal toolchain is the pinned one (R001.1)."""
    pin_file = FORMAL_DIR / "lean-toolchain"
    return pin_file.is_file() and pin_file.read_text().strip() == TOOLCHAIN_PIN


def model_oleans_fresh() -> list[str]:
    """The stale model sources: an olean that is missing or older than its
    source. Empty means the built artifacts are current model content."""
    stale: list[str] = []
    lib = FORMAL_DIR / ".lake" / "build" / "lib" / "lean"
    for rel in MODEL_SOURCES:
        src = FORMAL_DIR / rel
        olean = lib / (rel[: -len(".lean")] + ".olean")
        if not src.is_file():
            stale.append(f"{rel}: source missing")
        elif not olean.is_file():
            stale.append(f"{rel}: olean missing")
        elif olean.stat().st_mtime < src.stat().st_mtime:
            stale.append(f"{rel}: olean older than source")
    return stale


def theorems_missing(model_rel: str, *names: str) -> list[str]:
    """The named theorems a model file must declare (the row's formal
    name); empty means every declared theorem is present in the current
    model content."""
    text = (FORMAL_DIR / model_rel).read_text()
    return [name for name in names if f"theorem {name}" not in text]


# ── The reference semantics: brute-force least-fixpoint saturation ───────────
#
# Independent of the engine's algorithm AND of the model's evaluator: the
# least Herbrand model of the premises and the program, computed by naive
# round saturation over ground atoms. For the positive Horn language the
# least fixpoint is unique and order-independent, so this IS the reference
# semantics the R757 theorems talk about. Built-in atoms are evaluated over
# the fixture subset (filters die the branch; producers bind their first
# argument), mirroring `builtins.rs`.


def _local_name(pred: str) -> str:
    """Mirror of `syntax.rs` `local_name`."""
    bare = pred.lstrip("<").rstrip(">")
    parts = re.split(r"[#/]", bare)
    tail = parts[-1]
    return tail if tail else bare


def _pred_matches(rule_pred: str, fact_pred: str) -> bool:
    """Mirror of `syntax.rs` `pred_matches`."""
    if rule_pred == fact_pred:
        return True
    if rule_pred.startswith("<"):
        return False
    return _local_name(fact_pred) == rule_pred


def _builtin_name(pred: str) -> str | None:
    """Mirror of `builtins.rs` `swrl_builtin_name`."""
    if pred.startswith("swrlb:"):
        return pred[len("swrlb:") :]
    bare = pred.lstrip("<").rstrip(">")
    if bare.startswith(SWRLB_NS):
        return bare[len(SWRLB_NS) :]
    return None


def _resolve_val(term: RTerm, binding: dict[str, str]) -> str | None:
    kind, value = term
    if kind == "konst":
        return value
    return binding.get(value)


def _resolve_num(term: RTerm, binding: dict[str, str]) -> Fraction | None:
    value = _resolve_val(term, binding)
    if value is None or not _FIXTURE_NUMBER.match(value):
        return None
    return Fraction(value)


def _bind_or_check_num(
    out: RTerm, value: Fraction, binding: dict[str, str]
) -> list[tuple[str, str]] | None:
    """Mirror of `builtins.rs` `bind_or_check_num` over the fixture domain
    (exact rational comparison; the engine's 1e-9 tolerance never binds
    here because fixture differences are either zero or far above it)."""
    eps = Fraction(1, 10**9)
    kind, name = out
    if kind == "var":
        bound = binding.get(name)
        if bound is None:
            return [(name, fmt_number(value))]
        if _FIXTURE_NUMBER.match(bound) and abs(Fraction(bound) - value) < eps:
            return []
        return None
    if _FIXTURE_NUMBER.match(name) and abs(Fraction(name) - value) < eps:
        return []
    return None


def _bind_or_check_str(
    out: RTerm, value: str, binding: dict[str, str]
) -> list[tuple[str, str]] | None:
    """Mirror of `builtins.rs` `bind_or_check_str`."""
    kind, name = out
    if kind == "var":
        bound = binding.get(name)
        if bound is None:
            return [(name, value)]
        return [] if bound == value else None
    return [] if name == value else None


def _ascii_case(s: str, upper: bool) -> str:
    """ASCII-only case mapping (the declared boundary: the engine is
    Unicode-aware, the fixtures are ASCII)."""
    return "".join(
        chr(ord(c) - 32)
        if upper and "a" <= c <= "z"
        else chr(ord(c) + 32)
        if not upper and "A" <= c <= "Z"
        else c
        for c in s
    )


def _eval_builtin(
    name: str, args: Sequence[RTerm], binding: dict[str, str]
) -> list[tuple[str, str]] | None:
    """Mirror of `builtins.rs` `eval_builtin` over the fixture subset."""

    def val(i: int) -> str | None:
        return _resolve_val(args[i], binding) if i < len(args) else None

    def num(i: int) -> Fraction | None:
        return _resolve_num(args[i], binding) if i < len(args) else None

    if name in ("equal", "notEqual"):
        a, b = val(0), val(1)
        if a is None or b is None:
            return None
        if _FIXTURE_NUMBER.match(a) and _FIXTURE_NUMBER.match(b):
            eq = abs(Fraction(a) - Fraction(b)) < Fraction(1, 10**9)
        else:
            eq = a == b
        return [] if ((name == "equal") == eq) else None
    if name in ("lessThan", "lessThanOrEqual", "greaterThan", "greaterThanOrEqual"):
        na, nb = num(0), num(1)
        if na is None or nb is None:
            return None
        ok = {
            "lessThan": na < nb,
            "lessThanOrEqual": na <= nb,
            "greaterThan": na > nb,
        }.get(name, na >= nb)
        return [] if ok else None
    if name in ("contains", "startsWith", "endsWith"):
        a, b = val(0), val(1)
        if a is None or b is None:
            return None
        ok = {
            "contains": b in a,
            "startsWith": a.startswith(b),
        }.get(name, a.endswith(b))
        return [] if ok else None
    if name in ("add", "subtract", "multiply", "divide"):
        if not args:
            return None
        inputs = [num(i) for i in range(1, len(args))]
        if any(x is None for x in inputs):
            return None
        nums = [x for x in inputs if x is not None]
        if not nums:
            return None
        if name == "add":
            result = sum(nums, Fraction(0))
        elif name == "multiply":
            result = Fraction(1)
            for x in nums:
                result *= x
        elif name == "subtract":
            if len(nums) != 2:
                return None
            result = nums[0] - nums[1]
        else:
            if len(nums) != 2 or nums[1] == 0:
                return None
            result = nums[0] / nums[1]
        return _bind_or_check_num(args[0], result, binding)
    if name == "stringConcat":
        parts = [val(i) for i in range(1, len(args))]
        if any(p is None for p in parts):
            return None
        return _bind_or_check_str(
            args[0], "".join(p for p in parts if p is not None), binding
        )
    if name == "stringLength":
        s = val(1)
        if s is None:
            return None
        return _bind_or_check_num(args[0], Fraction(len(s)), binding)
    if name in ("upperCase", "lowerCase"):
        s = val(1)
        if s is None:
            return None
        return _bind_or_check_str(args[0], _ascii_case(s, name == "upperCase"), binding)
    return None


Key = tuple[str, tuple[str, ...]]


def _solutions(
    body: Sequence[PAtom],
    fact_rows: Sequence[Key],
    binding: dict[str, str],
) -> Iterator[dict[str, str]]:
    """The body join: every satisfying binding (mirror of `eval_at` /
    `eval_fact_atom` / `try_bind_tuple` over the fixture subset)."""
    if not body:
        yield dict(binding)
        return
    pred, terms = body[0]
    builtin = _builtin_name(pred)
    if builtin is not None:
        extra = _eval_builtin(builtin, terms, binding)
        if extra is None:
            return
        undo: list[str] = []
        ok = True
        for var, value in extra:
            current = binding.get(var)
            if current is None:
                binding[var] = value
                undo.append(var)
            elif current != value:
                ok = False
                break
        if ok:
            yield from _solutions(body[1:], fact_rows, binding)
        for var in undo:
            del binding[var]
        return
    for fact_key in fact_rows:
        fpred, fargs = fact_key
        if not _pred_matches(pred, fpred):
            continue
        if len(fargs) != len(terms):
            continue
        saved: list[str] = []
        ok = True
        for term, value in zip(terms, fargs, strict=True):
            kind, tval = term
            if kind == "konst":
                if tval != value:
                    ok = False
                    break
            else:
                current = binding.get(tval)
                if current is None:
                    binding[tval] = value
                    saved.append(tval)
                elif current != value:
                    ok = False
                    break
        if ok:
            yield from _solutions(body[1:], fact_rows, binding)
        for var in saved:
            del binding[var]


def _instantiate_head(
    terms: Sequence[RTerm], binding: dict[str, str]
) -> list[str] | None:
    """Mirror of `Engine::instantiate_head_args` (the union-find `rep` is
    the identity over the fixture domain)."""
    args: list[str] = []
    for kind, value in terms:
        if kind == "konst":
            args.append(value)
        else:
            bound = binding.get(value)
            if bound is None:
                return None
            args.append(bound)
    return args


def fixture_program(fx: Fixture) -> tuple[PRule, ...]:
    """The fixture's program: parsed RULE lines, or the materialised
    owl-mode built-in rules."""
    if fx.tbox is not None:
        return materialize_tbox(fx.tbox)
    return tuple(parse_rule(r) for r in fx.rules)


def reference_atoms(fx: Fixture, *, round_cap: int = ROUND_CAP) -> set[Key]:
    """The least Herbrand model of the fixture: naive round saturation.
    Raises FormalCheckFailed when the program has not saturated within the
    declared round cap (non-terminating in spirit)."""
    prules = fixture_program(fx)
    keys: set[Key] = {(f.pred, f.args) for f in fx.facts}
    fact_rows = sorted(keys)
    for _ in range(round_cap):
        derived: set[Key] = set()
        for rule in prules:
            for solution in _solutions(rule.body, fact_rows, {}):
                for hpred, hterms in rule.head:
                    inst = _instantiate_head(hterms, solution)
                    if inst is None:
                        continue
                    derived.add((hpred, tuple(inst)))
        added = derived - keys
        if not added:
            return keys
        keys |= added
        fact_rows = sorted(keys)
    raise FormalCheckFailed(
        f"fixture {fx.name}: the run did not reach a fixpoint within the "
        f"declared round cap ({round_cap})"
    )


def check_claimed_answers(fx: Fixture, claimed: set[Key]) -> None:
    """The planted-divergence refusal: a claimed answer set that differs
    from the reference semantics is refused with FORMAL_CHECK_FAILED."""
    reference = reference_atoms(fx)
    if claimed != reference:
        missing = sorted(reference - claimed)
        extra = sorted(claimed - reference)
        raise FormalCheckFailed(
            f"fixture {fx.name}: claimed answers diverge from the reference "
            f"semantics (missing {missing[:3]}, extra {extra[:3]})"
        )


# ── The fixture generator (seeded, deterministic) ────────────────────────────

_INDS = tuple(f"<http://ex.org/ind/a{i}>" for i in range(5))
_PROPS = tuple(f"<http://ex.org/prop/p{i}>" for i in range(7))
_CLASSES = tuple(f"<http://ex.org/class/C{i}>" for i in range(3))
_CONFS = (Fraction(1), Fraction(1, 2), Fraction(1, 4), Fraction(3, 4))


def _fmt_atom(pred: str, terms: Sequence[str]) -> str:
    return f"{pred}({','.join(terms)})"


def _generated_fixture(rng: random.Random, index: int) -> Fixture:
    facts: list[Fact] = []
    for _ in range(3 + rng.randrange(4)):
        args: tuple[str, ...]
        if rng.random() < 0.5:
            pred = rng.choice(_CLASSES)
            args = (rng.choice(_INDS),)
        else:
            pred = rng.choice(_PROPS)
            args = (rng.choice(_INDS), rng.choice(_INDS))
        facts.append(Fact(pred, args, rng.choice(_CONFS)))
    rules: list[str] = []
    for j in range(2 + rng.randrange(3)):
        shape = rng.randrange(4)
        conf = rng.choice(_CONFS)
        body: tuple[str, ...]
        head: tuple[str, ...]
        if shape == 0:  # chain: r(x,y) ^ r(y,z) -> s(x,z)
            r, s = rng.choice(_PROPS), rng.choice(_PROPS)
            body = (_fmt_atom(r, ("?x", "?y")), _fmt_atom(r, ("?y", "?z")))
            head = (_fmt_atom(s, ("?x", "?z")),)
        elif shape == 1:  # propagate: C(x) ^ r(x,y) -> D(y)
            c1, c2 = rng.choice(_CLASSES), rng.choice(_CLASSES)
            r = rng.choice(_PROPS)
            body = (_fmt_atom(c1, ("?x",)), _fmt_atom(r, ("?x", "?y")))
            head = (_fmt_atom(c2, ("?y",)),)
        elif shape == 2:  # reflect: r(x,y) -> r(y,x)
            r = rng.choice(_PROPS)
            body = (_fmt_atom(r, ("?x", "?y")),)
            head = (_fmt_atom(r, ("?y", "?x")),)
        else:  # copy: r(x,y) -> s(x,y)
            r, s = rng.choice(_PROPS), rng.choice(_PROPS)
            body = (_fmt_atom(r, ("?x", "?y")),)
            head = (_fmt_atom(s, ("?x", "?y")),)
        rules.append(
            f"gen{index}_{j}: {','.join(body)} -> {','.join(head)} @ {fmt_number(conf)}"
        )
    return Fixture(
        f"gen_{index:02d}", DEFAULT_RULE_MAX_STEPS, tuple(facts), tuple(rules), None
    )


def _handcrafted_fixtures() -> tuple[Fixture, ...]:
    """Hand-picked programs for the surfaces the seeded generator does not
    reach on its own: the built-in filters and producers, the local-name
    match, multi-heads, and confidence merging."""
    p = "<http://ex.org/prop/parent>"
    out: list[Fixture] = []
    out.append(
        Fixture(
            "hand_transitive",
            DEFAULT_RULE_MAX_STEPS,
            tuple(
                Fact("<http://ex.org/prop/p>", (_INDS[i], _INDS[i + 1]), Fraction(1))
                for i in range(4)
            ),
            ("anc: p(?x,?y),p(?y,?z) -> anc(?x,?z) @ 1",),
            None,
        )
    )
    out.append(
        Fixture(
            "hand_max_merge",
            DEFAULT_RULE_MAX_STEPS,
            (Fact("t", (_INDS[0],), Fraction(1)),),
            (
                "m1: t(?x) -> u(?x) @ 0.5",
                "m2: t(?x) -> u(?x) @ 0.75",
            ),
            None,
        )
    )
    out.append(
        Fixture(
            "hand_filter",
            DEFAULT_RULE_MAX_STEPS,
            (
                Fact("age", (_INDS[0], "25"), Fraction(1)),
                Fact("age", (_INDS[1], "17"), Fraction(1)),
            ),
            (
                "adult: age(?p,?a),swrlb:greaterThanOrEqual(?a,18) -> Adult(?p) @ 1",
                "twentyfive: age(?p,?a),swrlb:equal(?a,25) -> young(?p) @ 1",
            ),
            None,
        )
    )
    out.append(
        Fixture(
            "hand_producer",
            DEFAULT_RULE_MAX_STEPS,
            (Fact("score", (_INDS[0], "7"), Fraction(1)),),
            ("next: score(?p,?n),swrlb:add(?m,?n,1) -> next(?p,?m) @ 1",),
            None,
        )
    )
    out.append(
        Fixture(
            "hand_string_ops",
            DEFAULT_RULE_MAX_STEPS,
            (Fact("<http://ex.org/prop/name>", (_INDS[0], "alice"), Fraction(1)),),
            (
                'greet: name(?p,"alice"),swrlb:startsWith(?p,"al") -> hi(?p) @ 1',
                'lenn: name(?p,"alice"),swrlb:stringLength(?n,"alice") '
                "-> nlen(?p,?n) @ 1",
            ),
            None,
        )
    )
    out.append(
        Fixture(
            "hand_bare_vs_iri",
            DEFAULT_RULE_MAX_STEPS,
            (Fact(p, (_INDS[0], _INDS[1]), Fraction(1)),),
            ("bare: parent(?x,?y) -> kin(?x,?y) @ 1",),
            None,
        )
    )
    out.append(
        Fixture(
            "hand_multi_head",
            DEFAULT_RULE_MAX_STEPS,
            (Fact("t", (_INDS[0],), Fraction(1)),),
            ("two: t(?x) -> u(?x),v(?x) @ 0.5",),
            None,
        )
    )
    return tuple(out)


def _owl_fixture() -> Fixture:
    """The repository's own rule set: an owl-mode fixture exercising every
    materialised `owl_rules.rs` builtin (subclass, subprop, domain, range,
    symmetric, inverse, 2-chain). `owl:sameAs` heads and functional roles
    are outside the modelled language and never generated."""
    c0, c1, c2 = _CLASSES
    p0, p1, p2, p3, p4, p5, p6 = _PROPS
    tbox = TBoxSpec(
        gcis=((Fraction(3, 4), (c0, c1), c2),),
        sub_roles=((Fraction(1), p0, p1, "oracle-subprop"),),
        domains=((p2, c0),),
        ranges=((p2, c1),),
        symmetric=(p3,),
        inverses=((p4, p5),),
        chains=((Fraction(1), p6, p6, p6, "oracle-transitive"),),
    )
    return Fixture(
        "owl_rl_full",
        DEFAULT_RULE_MAX_STEPS,
        (
            Fact(c0, (_INDS[0],), Fraction(1)),
            Fact(c1, (_INDS[0],), Fraction(1)),
            Fact(p0, (_INDS[0], _INDS[1]), Fraction(1)),
            Fact(p2, (_INDS[0], _INDS[1]), Fraction(1)),
            Fact(p3, (_INDS[0], _INDS[1]), Fraction(1)),
            Fact(p4, (_INDS[0], _INDS[1]), Fraction(1)),
            Fact(p6, (_INDS[0], _INDS[1]), Fraction(1)),
            Fact(p6, (_INDS[1], _INDS[2]), Fraction(1)),
        ),
        (),
        tbox,
    )


# ── The exhaustive small domain (the oracle's stated small universe) ────────
#
# Two families over ONE tiny vocabulary — two individuals, one binary
# property, one class, two derived predicates — every predicate an IRI and
# every confidence 1, so the whole family is also the served-entry-point
# binding's vehicle (its facts round-trip through Turtle without losing
# identity or confidence; see the Rust harness's faithfulness filter):
#
#   * `exh_facts_*`: EVERY ground-fact subset of the six atoms over the
#     vocabulary (2^6 = 64 fixtures) under one fixed six-rule program —
#     the exhaustive fact-base domain;
#   * `exh_prog_*`: EVERY non-empty rule program of at most three rules
#     from the six-rule pool (C(6,1)+C(6,2)+C(6,3) = 41 fixtures) over one
#     fixed fact base — the stated-size exhaustive program domain.
#
# Every rule is non-expanding over the finite two-individual domain, so
# every fixture saturates (the reference checker's ROUND_CAP is never
# approached) and the planted-error self-check applies unchanged.
_EXH_INDS = ("<http://ex.org/ind/a0>", "<http://ex.org/ind/a1>")
_EXH_P = "<http://ex.org/prop/p>"
_EXH_Q = "<http://ex.org/prop/q>"
_EXH_C = "<http://ex.org/class/C>"
_EXH_D = "<http://ex.org/class/D>"

# The six atoms of the exhaustive fact domain, in a fixed order (subset
# bit i selects atom i).
_EXH_ATOMS: tuple[Fact, ...] = (
    Fact(_EXH_C, (_EXH_INDS[0],), Fraction(1)),
    Fact(_EXH_C, (_EXH_INDS[1],), Fraction(1)),
    Fact(_EXH_P, (_EXH_INDS[0], _EXH_INDS[0]), Fraction(1)),
    Fact(_EXH_P, (_EXH_INDS[0], _EXH_INDS[1]), Fraction(1)),
    Fact(_EXH_P, (_EXH_INDS[1], _EXH_INDS[0]), Fraction(1)),
    Fact(_EXH_P, (_EXH_INDS[1], _EXH_INDS[1]), Fraction(1)),
)

# The six-rule pool of the exhaustive program domain. Every head predicate
# is an IRI and every body atom range-restricted, so every program is in
# the modelled language and saturates on the finite domain.
_EXH_RULE_POOL: tuple[str, ...] = (
    f"exh_copy: {_EXH_P}(?x,?y) -> {_EXH_Q}(?x,?y) @ 1",
    f"exh_flip: {_EXH_P}(?x,?y) -> {_EXH_Q}(?y,?x) @ 1",
    f"exh_refl: {_EXH_P}(?x,?y) -> {_EXH_P}(?y,?x) @ 1",
    f"exh_comp: {_EXH_P}(?x,?y),{_EXH_P}(?y,?z) -> {_EXH_P}(?x,?z) @ 1",
    f"exh_prop: {_EXH_C}(?x),{_EXH_P}(?x,?y) -> {_EXH_C}(?y) @ 1",
    f"exh_clss: {_EXH_C}(?x) -> {_EXH_D}(?x) @ 1",
)

# The fixed fact base of the exhaustive program domain: one asymmetric
# edge pair plus one class instance (the pool's propagation and closure
# rules all have work to do over it).
_EXH_PROG_BASE: tuple[Fact, ...] = (
    Fact(_EXH_P, (_EXH_INDS[0], _EXH_INDS[1]), Fraction(1)),
    Fact(_EXH_P, (_EXH_INDS[1], _EXH_INDS[0]), Fraction(1)),
    Fact(_EXH_C, (_EXH_INDS[0],), Fraction(1)),
)

# The stated exhaustive program size: every non-empty subset of the pool up
# to this many rules is one fixture.
_EXH_MAX_PROGRAM_SIZE = 3


def _exhaustive_fixtures() -> tuple[Fixture, ...]:
    """The exhaustive small domain: every fact subset under the fixed
    program, then every program up to the stated size over the fixed fact
    base. Enumerated in index order, so the family is byte-stable."""
    out: list[Fixture] = []
    for mask in range(1 << len(_EXH_ATOMS)):
        facts = tuple(atom for bit, atom in enumerate(_EXH_ATOMS) if mask >> bit & 1)
        out.append(
            Fixture(
                f"exh_facts_{mask:02d}",
                DEFAULT_RULE_MAX_STEPS,
                facts,
                _EXH_RULE_POOL,
                None,
            )
        )
    indices = tuple(
        combo
        for size in range(1, _EXH_MAX_PROGRAM_SIZE + 1)
        for combo in combinations(range(len(_EXH_RULE_POOL)), size)
    )
    for idx, combo in enumerate(indices):
        out.append(
            Fixture(
                f"exh_prog_{idx:02d}",
                DEFAULT_RULE_MAX_STEPS,
                _EXH_PROG_BASE,
                tuple(_EXH_RULE_POOL[i] for i in combo),
                None,
            )
        )
    return tuple(out)


def generate(seed: int = 20261213, count: int = 200) -> tuple[Fixture, ...]:
    """The deterministic fixture set: `count` seeded generated programs,
    the exhaustive small domain (every fact subset + every program up to
    the stated size), the handcrafted programs, and the owl-mode
    built-in-rule fixture. The seed is part of the committed file's
    identity — a different seed is a different (still valid) fixture set,
    never a silent edit."""
    rng = random.Random(seed)
    generated = tuple(_generated_fixture(rng, i) for i in range(count))
    return (
        *generated,
        *_exhaustive_fixtures(),
        *_handcrafted_fixtures(),
        _owl_fixture(),
    )


# ── The model side: run the Lean oracle under the pinned toolchain ────────────


def _lake_cmd() -> str | None:
    lake = shutil.which("lake")
    if lake:
        return lake
    elan_home = os.environ.get("ELAN_HOME")
    if elan_home:
        candidate = Path(elan_home) / "bin" / "lake"
        if candidate.exists():
            return str(candidate)
    return None


def lean_toolchain_available() -> bool:
    return _lake_cmd() is not None


def _model_oleans_built() -> bool:
    lib = FORMAL_DIR / ".lake" / "build" / "lib" / "lean"
    roots = [
        "reasoning",
        "models/reasoning_language",
        "models/reasoning_soundness",
        "models/reasoning_stratification",
        "models/reasoning_fixpoint",
        "models/reasoning_equivalence",
    ]
    return all((lib / f"{root}.olean").exists() for root in roots)


def run_lean_oracle(
    *, build_if_missing: bool = False, timeout: int = 900
) -> dict[str, Any]:
    """Run the model evaluator on the committed fixtures and return its
    JSON answers. The toolchain is the pinned one only
    (MEDULLA-FORMAL-VERIFICATION-R001.1); the model runs from the built
    artifacts, never re-proved."""
    lake = _lake_cmd()
    if lake is None:
        raise RuntimeError(
            "pinned Lean toolchain not available: `lake` is not on PATH "
            "and ELAN_HOME is unset"
        )
    if not _model_oleans_built():
        if not build_if_missing:
            raise RuntimeError(
                "model artifacts not built: run `lake build` in formal/ first"
            )
        subprocess.run([lake, "build"], cwd=FORMAL_DIR, check=True, timeout=timeout)
    proc = subprocess.run(
        [lake, "env", "lean", "oracle/run_oracle.lean"],
        cwd=FORMAL_DIR,
        capture_output=True,
        text=True,
        timeout=timeout,
    )
    if proc.returncode != 0:
        raise RuntimeError(
            f"Lean oracle failed (exit {proc.returncode}):\n{proc.stderr}"
        )
    return json.loads(proc.stdout)


def time_lean_oracle(**kwargs: Any) -> tuple[dict[str, Any], float]:
    """Run the model side and record its wall clock (the row's budget
    evidence: one model check stays at or below 900 s)."""
    started = time.monotonic()
    answers = run_lean_oracle(**kwargs)
    return answers, time.monotonic() - started


# ── Query-rewrite model binding (MEDULLA-FEDERATED-QUERY-R757.1) ────────────
#
# The rewrite model's battery (`formal/models/query_rewrites.lean`, driver
# `formal/oracle/run_rewrites.lean`): the engine's answer-preserving rewrite
# cases must preserve the answer set, and the planted answer-changing cases
# must be refused — FORMAL_CHECK_FAILED, never waved through. The reference
# computation below is independent of the model: it recomputes each case's
# answer sets from the case data the driver reports and refuses any
# disagreement, model verdict included.


def _rewrite_oleans_built() -> bool:
    lib = FORMAL_DIR / ".lake" / "build" / "lib" / "lean"
    return all(
        (lib / f"{root}.olean").exists()
        for root in ("queries", "models/query_rewrites")
    )


def _parse_rewrite_rows(field: str) -> list[tuple[str, int]]:
    """`;`-separated `key:payload` rows; the empty field is the empty
    list."""
    if field == "":
        return []
    rows: list[tuple[str, int]] = []
    for item in field.split(";"):
        key, sep, payload = item.partition(":")
        if not sep or not payload.lstrip("+-").isdigit():
            raise FormalCheckFailed(f"rewrite driver row {item!r} is malformed")
        rows.append((key, int(payload)))
    return rows


def _parse_rewrite_key_list(field: str) -> list[str] | None:
    """`-` is none; otherwise the `;`-separated key list (possibly empty)."""
    if field == "-":
        return None
    return [] if field == "" else field.split(";")


def _parse_rewrite_case(line: str) -> dict[str, Any]:
    fields = line.split("\t")
    if len(fields) != 11:
        raise FormalCheckFailed(
            f"rewrite driver line has {len(fields)} fields, expected 11: {line!r}"
        )
    (
        name,
        rule,
        rule_arg,
        fetch,
        source_limit,
        join_keys,
        limit,
        source,
        verdict,
        before,
        after,
    ) = fields
    if rule not in ("keyPushdown", "limitPushdown"):
        raise FormalCheckFailed(f"rewrite case {name!r}: unknown rule {rule!r}")
    if verdict not in ("0", "1"):
        raise FormalCheckFailed(f"rewrite case {name!r}: bad verdict {verdict!r}")
    return {
        "name": name,
        "rule": rule,
        "rule_arg": _parse_rewrite_key_list(rule_arg),
        "fetch": _parse_rewrite_key_list(fetch),
        "source_limit": None if source_limit == "-" else int(source_limit),
        "join": [] if join_keys == "" else join_keys.split(";"),
        "limit": None if limit == "-" else int(limit),
        "source": _parse_rewrite_rows(source),
        "sound": verdict == "1",
        "before": _parse_rewrite_rows(before),
        "after": _parse_rewrite_rows(after),
    }


def run_rewrite_model(
    *, build_if_missing: bool = False, timeout: int = 900
) -> dict[str, list[dict[str, Any]]]:
    """Run the rewrite model's battery driver and return its engine and
    planted sections. The toolchain is the pinned one only
    (MEDULLA-FORMAL-VERIFICATION-R001.1); the model runs from the built
    artifacts, never re-proved."""
    lake = _lake_cmd()
    if lake is None:
        raise RuntimeError(
            "pinned Lean toolchain not available: `lake` is not on PATH "
            "and ELAN_HOME is unset"
        )
    if not _rewrite_oleans_built():
        if not build_if_missing:
            raise RuntimeError(
                "model artifacts not built: run `lake build` in formal/ first"
            )
        subprocess.run([lake, "build"], cwd=FORMAL_DIR, check=True, timeout=timeout)
    proc = subprocess.run(
        [lake, "env", "lean", "oracle/run_rewrites.lean"],
        cwd=FORMAL_DIR,
        capture_output=True,
        text=True,
        timeout=timeout,
    )
    if proc.returncode != 0:
        raise RuntimeError(
            f"Lean rewrite driver failed (exit {proc.returncode}):\n{proc.stderr}"
        )
    sections: dict[str, list[dict[str, Any]]] = {"engine": [], "planted": []}
    current: str | None = None
    for line in proc.stdout.splitlines():
        if line == "#engine":
            current = "engine"
        elif line == "#planted":
            current = "planted"
        elif current is None:
            raise FormalCheckFailed(
                f"rewrite driver output before the first section: {line!r}"
            )
        else:
            sections[current].append(_parse_rewrite_case(line))
    if not sections["engine"] or not sections["planted"]:
        raise FormalCheckFailed("rewrite driver reported an empty battery section")
    return sections


def _ref_answers(
    source: list[tuple[str, int]],
    fetch: list[str] | None,
    source_limit: int | None,
    join: list[str],
    limit: int | None,
) -> list[tuple[str, int]]:
    """The reference answer pipeline: fetch (source-side key filter),
    source-side limit, join against the local keys, final limit."""
    rows = source
    if fetch is not None:
        rows = [r for r in rows if r[0] in fetch]
    if source_limit is not None:
        rows = rows[:source_limit]
    rows = [r for r in rows if r[0] in join]
    if limit is not None:
        rows = rows[:limit]
    return rows


def check_rewrite_case(case: dict[str, Any]) -> list[tuple[str, int]]:
    """The row's check (MEDULLA-FEDERATED-QUERY-R757.1): a rewrite case is
    accepted exactly when the model's checker accepts it AND the
    independent reference computation agrees — the precondition holds (the
    plan is unpushed), the rule's preservation condition holds, the
    rewritten plan returns exactly the answers the original returns, and
    the model's reported answer sets equal the reference's. Anything else
    is refused with FORMAL_CHECK_FAILED — a planted answer-changing rule
    is never waved through."""
    fetch, source_limit = case["fetch"], case["source_limit"]
    join, limit, source = case["join"], case["limit"], case["source"]
    precondition = fetch is None and source_limit is None
    if case["rule"] == "keyPushdown":
        sound = all(k in (case["rule_arg"] or []) for k in join)
        after_fetch, after_source_limit = case["rule_arg"], source_limit
    else:
        sound = all(r[0] in join for r in source)
        after_fetch, after_source_limit = fetch, limit
    before = _ref_answers(source, fetch, source_limit, join, limit)
    after = _ref_answers(source, after_fetch, after_source_limit, join, limit)
    model_agrees = (
        case["before"] == before
        and case["after"] == after
        and case["sound"] == bool(precondition and sound and before == after)
    )
    if not (
        case["sound"] and precondition and sound and before == after and model_agrees
    ):
        raise FormalCheckFailed(
            f"rewrite case {case['name']!r} refused: model verdict "
            f"{int(case['sound'])}, precondition {precondition}, rule "
            f"condition {sound}, answers preserved {before == after}, model "
            f"agrees {model_agrees}"
        )
    return before


# ── The query-translation battery (MEDULLA-FEDERATED-QUERY-R757.2) ───────────


def _translation_oleans_built() -> bool:
    lib = FORMAL_DIR / ".lake" / "build" / "lib" / "lean"
    return all(
        (lib / f"{root}.olean").exists()
        for root in ("queries", "models/query_translation")
    )


def _parse_answers(field: str) -> list[list[int]]:
    """`;`-separated tuples of `,`-separated node ids; the empty field
    is the empty answer set."""
    if field == "":
        return []
    return [[int(node) for node in tuple_.split(",")] for tuple_ in field.split(";")]


def _parse_translation_case(line: str, kind: str) -> dict[str, Any]:
    name, verdict, engine, translated = line.split("\t")
    return {
        "name": name,
        "kind": kind,
        "verdict": verdict == "1",
        "engine": _parse_answers(engine),
        "translated": _parse_answers(translated),
    }


def run_translation_model(
    *, build_if_missing: bool = False, timeout: int = 900
) -> dict[str, list[dict[str, Any]]]:
    """Run the translation model's battery driver and return its engine
    and planted sections. The toolchain is the pinned one only
    (MEDULLA-FORMAL-VERIFICATION-R001.1); the model runs from the built
    artifacts, never re-proved."""
    lake = _lake_cmd()
    if lake is None:
        raise RuntimeError(
            "pinned Lean toolchain not available: `lake` is not on PATH "
            "and ELAN_HOME is unset"
        )
    if not _translation_oleans_built():
        if not build_if_missing:
            raise RuntimeError(
                "model artifacts not built: run `lake build` in formal/ first"
            )
        subprocess.run([lake, "build"], cwd=FORMAL_DIR, check=True, timeout=timeout)
    proc = subprocess.run(
        [lake, "env", "lean", "oracle/run_translation.lean"],
        cwd=FORMAL_DIR,
        capture_output=True,
        text=True,
        timeout=timeout,
    )
    if proc.returncode != 0:
        raise RuntimeError(
            f"Lean translation driver failed (exit {proc.returncode}):\n{proc.stderr}"
        )
    sections: dict[str, list[dict[str, Any]]] = {"engine": [], "planted": []}
    current: str | None = None
    for line in proc.stdout.splitlines():
        if line == "#engine":
            current = "engine"
        elif line == "#planted":
            current = "planted"
        elif current is None:
            raise FormalCheckFailed(
                f"translation driver output before the first section: {line!r}"
            )
        else:
            sections[current].append(_parse_translation_case(line, current))
    if not sections["engine"] or not sections["planted"]:
        raise FormalCheckFailed("translation driver reported an empty battery section")
    return sections


def check_translation_case(case: dict[str, Any]) -> list[list[int]]:
    """The row's check (MEDULLA-FEDERATED-QUERY-R757.2): a translation
    case is accepted exactly when the compiled translation's answer set
    equals the original query's answer set AND the model's reported
    verdict is honest about it. Anything else is refused with
    FORMAL_CHECK_FAILED — a planted translation error is never waved
    through."""
    preserves = case["engine"] == case["translated"]
    honest = case["verdict"] == preserves
    if not (preserves and honest):
        raise FormalCheckFailed(
            f"translation case {case['name']!r} refused: model verdict "
            f"{int(case['verdict'])}, answers preserved {preserves}"
        )
    return case["engine"]


# ── The incremental-view battery (MEDULLA-INCREMENTAL-VIEWS-R017.1) ──────────


def _ivm_oleans_built() -> bool:
    lib = FORMAL_DIR / ".lake" / "build" / "lib" / "lean"
    return all(
        (lib / f"{root}.olean").exists()
        for root in ("incremental", "models/incremental_views")
    )


def _parse_view(field: str) -> list[int]:
    """`,`-separated node indices in the canonical serving order; the
    empty field is the empty view."""
    if field == "":
        return []
    return [int(node) for node in field.split(",")]


def _parse_ivm_case(line: str, kind: str) -> dict[str, Any]:
    name, verdict, maintained, recompute = line.split("\t")
    return {
        "name": name,
        "kind": kind,
        "verdict": verdict == "1",
        "maintained": _parse_view(maintained),
        "recompute": _parse_view(recompute),
    }


def run_incremental_model(
    *, build_if_missing: bool = False, timeout: int = 900
) -> dict[str, list[dict[str, Any]]]:
    """Run the incremental-view model's battery driver and return its
    engine and planted sections. The toolchain is the pinned one only
    (MEDULLA-FORMAL-VERIFICATION-R001.1); the model runs from the built
    artifacts, never re-proved."""
    lake = _lake_cmd()
    if lake is None:
        raise RuntimeError(
            "pinned Lean toolchain not available: `lake` is not on PATH "
            "and ELAN_HOME is unset"
        )
    if not _ivm_oleans_built():
        if not build_if_missing:
            raise RuntimeError(
                "model artifacts not built: run `lake build` in formal/ first"
            )
        subprocess.run([lake, "build"], cwd=FORMAL_DIR, check=True, timeout=timeout)
    proc = subprocess.run(
        [lake, "env", "lean", "oracle/run_incremental.lean"],
        cwd=FORMAL_DIR,
        capture_output=True,
        text=True,
        timeout=timeout,
    )
    if proc.returncode != 0:
        raise RuntimeError(
            f"Lean incremental-view driver failed (exit {proc.returncode}):\n"
            f"{proc.stderr}"
        )
    sections: dict[str, list[dict[str, Any]]] = {"engine": [], "planted": []}
    current: str | None = None
    for line in proc.stdout.splitlines():
        if line == "#engine":
            current = "engine"
        elif line == "#planted":
            current = "planted"
        elif current is None:
            raise FormalCheckFailed(
                f"incremental-view driver output before the first section: {line!r}"
            )
        else:
            sections[current].append(_parse_ivm_case(line, current))
    if not sections["engine"] or not sections["planted"]:
        raise FormalCheckFailed(
            "incremental-view driver reported an empty battery section"
        )
    return sections


def check_ivm_case(case: dict[str, Any]) -> list[int]:
    """The row's check (MEDULLA-INCREMENTAL-VIEWS-R017.1): a maintenance
    case is accepted exactly when the incrementally maintained view equals
    the full-recompute view AND the model's reported verdict is honest
    about it. Anything else is refused with FORMAL_CHECK_FAILED — a planted
    maintenance rule is never waved through."""
    agrees = case["maintained"] == case["recompute"]
    honest = case["verdict"] == agrees
    if not (agrees and honest):
        raise FormalCheckFailed(
            f"incremental-view case {case['name']!r} refused: model verdict "
            f"{int(case['verdict'])}, views agree {agrees}"
        )
    return case["maintained"]


# ── The wire round-trip battery (MEDULLA-CONTRACT-R081.1) ────────────────────


def _wire_oleans_built() -> bool:
    lib = FORMAL_DIR / ".lake" / "build" / "lib" / "lean"
    return all(
        (lib / f"{root}.olean").exists() for root in ("wire", "models/wire_round_trip")
    )


def _parse_wire_case(line: str, kind: str) -> dict[str, Any]:
    name, verdict, holds, detail = line.split("\t")
    return {
        "name": name,
        "kind": kind,
        "verdict": verdict == "1",
        "holds": holds == "1",
        "detail": detail,
    }


def run_wire_model(
    *, build_if_missing: bool = False, timeout: int = 900
) -> dict[str, list[dict[str, Any]]]:
    """Run the wire model's battery driver and return its engine, malformed
    and planted sections. The toolchain is the pinned one only
    (MEDULLA-FORMAL-VERIFICATION-R001.1); the model runs from the built
    artifacts, never re-proved."""
    lake = _lake_cmd()
    if lake is None:
        raise RuntimeError(
            "pinned Lean toolchain not available: `lake` is not on PATH "
            "and ELAN_HOME is unset"
        )
    if not _wire_oleans_built():
        if not build_if_missing:
            raise RuntimeError(
                "model artifacts not built: run `lake build` in formal/ first"
            )
        subprocess.run([lake, "build"], cwd=FORMAL_DIR, check=True, timeout=timeout)
    proc = subprocess.run(
        [lake, "env", "lean", "oracle/run_wire_round_trip.lean"],
        cwd=FORMAL_DIR,
        capture_output=True,
        text=True,
        timeout=timeout,
    )
    if proc.returncode != 0:
        raise RuntimeError(
            f"Lean wire driver failed (exit {proc.returncode}):\n{proc.stderr}"
        )
    sections: dict[str, list[dict[str, Any]]] = {
        "engine": [],
        "malformed": [],
        "planted": [],
    }
    current: str | None = None
    for line in proc.stdout.splitlines():
        if line == "#engine":
            current = "engine"
        elif line == "#malformed":
            current = "malformed"
        elif line == "#planted":
            current = "planted"
        elif current is None:
            raise FormalCheckFailed(
                f"wire driver output before the first section: {line!r}"
            )
        else:
            sections[current].append(_parse_wire_case(line, current))
    if not sections["engine"] or not sections["planted"]:
        raise FormalCheckFailed("wire driver reported an empty battery section")
    return sections


def check_wire_case(case: dict[str, Any]) -> str:
    """The row's check (MEDULLA-CONTRACT-R081.1): a case is accepted exactly
    when the round-trip identity holds for it AND the model's reported
    verdict is honest about it. Anything else is refused with
    FORMAL_CHECK_FAILED — a planted decoder is never waved through, and a
    malformed wire is never accepted as a round-trip."""
    holds = case["holds"]
    honest = case["verdict"] == holds
    if not (holds and honest):
        raise FormalCheckFailed(
            f"wire case {case['name']!r} refused: model verdict "
            f"{int(case['verdict'])}, round-trip holds {holds}"
        )
    return case["detail"]


# ── The schema-evolution battery (MEDULLA-CONTRACT-R081.2) ──────────────────


def _schema_oleans_built() -> bool:
    lib = FORMAL_DIR / ".lake" / "build" / "lib" / "lean"
    return all(
        (lib / f"{root}.olean").exists() for root in ("wire", "models/schema_evolution")
    )


def _parse_schema_case(line: str, kind: str) -> dict[str, Any]:
    name, verdict, holds, detail = line.split("\t")
    return {
        "name": name,
        "kind": kind,
        "verdict": verdict == "1",
        "holds": holds == "1",
        "detail": detail,
    }


def run_schema_evolution_model(
    *, build_if_missing: bool = False, timeout: int = 900
) -> dict[str, list[dict[str, Any]]]:
    """Run the schema-evolution model's battery driver and return its
    engine, malformed and planted sections. The toolchain is the pinned one
    only (MEDULLA-FORMAL-VERIFICATION-R001.1); the model runs from the built
    artifacts, never re-proved."""
    lake = _lake_cmd()
    if lake is None:
        raise RuntimeError(
            "pinned Lean toolchain not available: `lake` is not on PATH "
            "and ELAN_HOME is unset"
        )
    if not _schema_oleans_built():
        if not build_if_missing:
            raise RuntimeError(
                "model artifacts not built: run `lake build` in formal/ first"
            )
        subprocess.run([lake, "build"], cwd=FORMAL_DIR, check=True, timeout=timeout)
    proc = subprocess.run(
        [lake, "env", "lean", "oracle/run_schema_evolution.lean"],
        cwd=FORMAL_DIR,
        capture_output=True,
        text=True,
        timeout=timeout,
    )
    if proc.returncode != 0:
        raise RuntimeError(
            "Lean schema-evolution driver failed "
            f"(exit {proc.returncode}):\n{proc.stderr}"
        )
    sections: dict[str, list[dict[str, Any]]] = {
        "engine": [],
        "malformed": [],
        "planted": [],
    }
    current: str | None = None
    for line in proc.stdout.splitlines():
        if line == "#engine":
            current = "engine"
        elif line == "#malformed":
            current = "malformed"
        elif line == "#planted":
            current = "planted"
        elif current is None:
            raise FormalCheckFailed(
                f"schema-evolution driver output before the first section: {line!r}"
            )
        else:
            sections[current].append(_parse_schema_case(line, current))
    if not sections["engine"] or not sections["planted"]:
        raise FormalCheckFailed(
            "schema-evolution driver reported an empty battery section"
        )
    return sections


def check_schema_evolution_case(case: dict[str, Any]) -> str:
    """The row's check (MEDULLA-CONTRACT-R081.2): a case is accepted exactly
    when the compatibility claim holds for it AND the model's reported
    verdict is honest about it. Anything else is refused with
    FORMAL_CHECK_FAILED — a planted evolution is never waved through, and a
    payload missing a core field is never accepted as readable."""
    holds = case["holds"]
    honest = case["verdict"] == holds
    if not (holds and honest):
        raise FormalCheckFailed(
            f"schema-evolution case {case['name']!r} refused: model verdict "
            f"{int(case['verdict'])}, compatibility holds {holds}"
        )
    return case["detail"]


# ── The shape-validation battery (MEDULLA-FEDERATED-QUERY-R757.6) ────────────

_CC_MIN_COUNT = "http://www.w3.org/ns/shacl#MinCountConstraintComponent"
_CC_MAX_COUNT = "http://www.w3.org/ns/shacl#MaxCountConstraintComponent"
_CC_HAS_VALUE = "http://www.w3.org/ns/shacl#HasValueConstraintComponent"
_CC_IN = "http://www.w3.org/ns/shacl#InConstraintComponent"


def _shape_oleans_built() -> bool:
    lib = FORMAL_DIR / ".lake" / "build" / "lib" / "lean"
    return all(
        (lib / f"{root}.olean").exists()
        for root in ("queries", "models/shape_validation")
    )


def _shape_opt(tok: str) -> str | None:
    return None if tok == "-" else tok


def _shape_triples(field: str) -> list[tuple[str, str, str]]:
    if not field:
        return []
    out = []
    for triple in field.split(";"):
        subject, predicate, obj = triple.split(",")
        out.append((subject, predicate, obj))
    return out


def _shape_violations(
    field: str,
) -> list[tuple[str, str, str, str | None]]:
    if not field:
        return []
    out = []
    for violation in field.split(";"):
        focus, shape, component, value = violation.split(",")
        out.append((focus, shape, component, _shape_opt(value)))
    return out


def _shape_shacl_shapes(field: str) -> list[dict[str, Any]]:
    if not field:
        return []
    out = []
    for shape in field.split(";"):
        name, focus, path, min_count, max_count, has_value, allowed = shape.split(",")
        out.append(
            {
                "shape": name,
                "focus": focus,
                "path": _shape_opt(path),
                "minCount": None if min_count == "-" else int(min_count),
                "maxCount": None if max_count == "-" else int(max_count),
                "hasValue": _shape_opt(has_value),
                "allowed": None if allowed == "-" else allowed.split("+"),
            }
        )
    return out


def _shape_shex_shape(field: str) -> dict[str, Any]:
    closed, extra, constraints = field.split(",", 2)
    parsed = []
    if constraints:
        for constraint in constraints.split(";"):
            pred, values, min_count, max_count = constraint.split(",")
            parsed.append(
                {
                    "pred": pred,
                    "values": None if values == "-" else values.split("+"),
                    "min": int(min_count),
                    "max": None if max_count == "-" else int(max_count),
                }
            )
    return {
        "closed": closed == "1",
        "extra": [] if extra == "-" else extra.split("+"),
        "constraints": parsed,
    }


def _shape_entries(field: str) -> list[tuple[str, str]]:
    if not field:
        return []
    out: list[tuple[str, str]] = []
    for entry in field.split(";"):
        node, label = entry.split(",")
        out.append((node, label))
    return out


def _ref_shacl_declared(
    shapes: list[dict[str, Any]],
    graph: list[tuple[str, str, str]],
) -> tuple[list[tuple[str, str, str, str | None]], bool]:
    """The standard's declared SHACL violations for the fragment — the
    independent reference: a node shape's value set is the focus itself,
    a property shape's is its path's objects; the four components in the
    engine's evaluation order (min, max, hasValue set-level, then in per
    value node), shapes in input order. `conforms` derived: no results."""
    out: list[tuple[str, str, str, str | None]] = []
    for s in shapes:
        if s["path"] is None:
            values = [s["focus"]]
        else:
            values = [
                o for (sub, p, o) in graph if sub == s["focus"] and p == s["path"]
            ]
        if s["minCount"] is not None and len(values) < s["minCount"]:
            out.append((s["focus"], s["shape"], _CC_MIN_COUNT, None))
        if s["maxCount"] is not None and s["maxCount"] < len(values):
            out.append((s["focus"], s["shape"], _CC_MAX_COUNT, None))
        if s["hasValue"] is not None and s["hasValue"] not in values:
            out.append((s["focus"], s["shape"], _CC_HAS_VALUE, None))
        if s["allowed"] is not None:
            for x in values:
                if x not in s["allowed"]:
                    out.append((s["focus"], s["shape"], _CC_IN, x))
    return out, not out


def _ref_shex_declared(
    shape: dict[str, Any],
    graph: list[tuple[str, str, str]],
    entries: list[tuple[str, str]],
) -> tuple[list[bool], bool]:
    """The standard's declared ShEx verdicts — the independent reference:
    per entry, every constraint's eligible-arc count within its bounds,
    and — ONLY for a closed shape — every arc either in the shape's extra
    predicate list or eligible for some constraint (the engine's
    `match_shape` closed gate). Refuses when the constraint predicates are
    not distinct: the model's exactness theorem carries that precondition,
    and without it the reference does not claim exactness."""
    preds = [c["pred"] for c in shape["constraints"]]
    if len(set(preds)) != len(preds):
        raise FormalCheckFailed(
            "ShEx shape has non-distinct constraint predicates: the "
            "declared side is exact only under predicatesDistinct"
        )
    verdicts: list[bool] = []
    for node, _label in entries:
        arcs = [(p, o) for (sub, p, o) in graph if sub == node]
        ok = True
        for c in shape["constraints"]:
            eligible = [
                (p, o)
                for (p, o) in arcs
                if p == c["pred"] and (c["values"] is None or o in c["values"])
            ]
            n = len(eligible)
            if not (c["min"] <= n and (c["max"] is None or n <= c["max"])):
                ok = False
        if ok and shape["closed"]:
            for p, o in arcs:
                covered = any(
                    c["pred"] == p and (c["values"] is None or o in c["values"])
                    for c in shape["constraints"]
                )
                if p not in shape["extra"] and not covered:
                    ok = False
        verdicts.append(ok)
    return verdicts, all(verdicts)


def _parse_shape_case(line: str, kind: str, planted: bool) -> dict[str, Any]:
    name, verdict, holds, detail = line.split("\t")
    return {
        "name": name,
        "kind": kind,
        "planted": planted,
        "verdict": verdict == "1",
        "holds": holds == "1",
        "detail": detail,
    }


def run_shape_validation_model(
    *, build_if_missing: bool = False, timeout: int = 900
) -> dict[str, list[dict[str, Any]]]:
    """Run the shape-validation model's battery driver and return its
    engine and planted sections (every case tagged `shacl`/`shex`). The
    toolchain is the pinned one only (MEDULLA-FORMAL-VERIFICATION-R001.1);
    the model runs from the built artifacts, never re-proved."""
    lake = _lake_cmd()
    if lake is None:
        raise RuntimeError(
            "pinned Lean toolchain not available: `lake` is not on PATH "
            "and ELAN_HOME is unset"
        )
    if not _shape_oleans_built():
        if not build_if_missing:
            raise RuntimeError(
                "model artifacts not built: run `lake build` in formal/ first"
            )
        subprocess.run(
            [lake, "build", "queries"],
            cwd=FORMAL_DIR,
            check=True,
            timeout=timeout,
        )
    proc = subprocess.run(
        [lake, "env", "lean", "oracle/run_shape_validation.lean"],
        cwd=FORMAL_DIR,
        capture_output=True,
        text=True,
        timeout=timeout,
    )
    if proc.returncode != 0:
        raise RuntimeError(
            "Lean shape-validation driver failed "
            f"(exit {proc.returncode}):\n{proc.stderr}"
        )
    sections: dict[str, list[dict[str, Any]]] = {"engine": [], "planted": []}
    current: tuple[str, str] | None = None
    for line in proc.stdout.splitlines():
        if line == "#engine-shacl":
            current = ("engine", "shacl")
        elif line == "#engine-shex":
            current = ("engine", "shex")
        elif line == "#planted-shacl":
            current = ("planted", "shacl")
        elif line == "#planted-shex":
            current = ("planted", "shex")
        elif current is None:
            raise FormalCheckFailed(
                f"shape-validation driver output before the first section: {line!r}"
            )
        else:
            section, kind = current
            sections[section].append(
                _parse_shape_case(line, kind, section == "planted")
            )
    if not sections["engine"] or not sections["planted"]:
        raise FormalCheckFailed(
            "shape-validation driver reported an empty battery section"
        )
    return sections


def check_shape_validation_case(case: dict[str, Any]) -> str:
    """The row's check (MEDULLA-FEDERATED-QUERY-R757.6): a case is accepted
    exactly when the model's checker accepts the committed report, the
    driver's ground truth holds (the engine pipeline equals the committed
    declared set, conforms derived), AND the independent reference
    computation agrees with the declared side. Anything else is refused
    with FORMAL_CHECK_FAILED — a planted invented or missed violation is
    never waved through, and a declared set the standard does not define is
    never blessed."""
    if not (case["verdict"] and case["holds"]):
        raise FormalCheckFailed(
            f"shape-validation case {case['name']!r} refused: model verdict "
            f"{int(case['verdict'])}, ground truth holds {int(case['holds'])}"
        )
    detail = case["detail"]
    if case["kind"] == "shacl":
        rep_conforms, rep_field, decl_field, shapes_field, graph_field = detail.split(
            "|", 4
        )
        reported = _shape_violations(rep_field)
        declared = _shape_violations(decl_field)
        reference, conforms = _ref_shacl_declared(
            _shape_shacl_shapes(shapes_field), _shape_triples(graph_field)
        )
        if declared != reference:
            raise FormalCheckFailed(
                f"shape-validation case {case['name']!r}: the declared SHACL "
                "violations are not what the standard defines"
            )
        if reported != declared or (rep_conforms == "1") != conforms:
            raise FormalCheckFailed(
                f"shape-validation case {case['name']!r}: the reported report "
                "is not exactly the declared set with conforms derived"
            )
    else:
        (
            rep_conforms,
            rep_field,
            decl_field,
            shape_field,
            graph_field,
            entries_field,
        ) = detail.split("|", 5)
        rep_verdicts = [v == "1" for v in rep_field.split(";")] if rep_field else []
        decl_verdicts = [v == "1" for v in decl_field.split(";")] if decl_field else []
        shex_reference, conforms = _ref_shex_declared(
            _shape_shex_shape(shape_field),
            _shape_triples(graph_field),
            _shape_entries(entries_field),
        )
        if decl_verdicts != shex_reference:
            raise FormalCheckFailed(
                f"shape-validation case {case['name']!r}: the declared ShEx "
                "verdicts are not what the standard defines"
            )
        if rep_verdicts != decl_verdicts or (rep_conforms == "1") != conforms:
            raise FormalCheckFailed(
                f"shape-validation case {case['name']!r}: the reported report "
                "is not exactly the declared verdicts with conforms derived"
            )
    return detail


# ── Answer comparison ────────────────────────────────────────────────────────


def _canonical_answers(raw: dict[str, Any]) -> dict[str, dict[str, Any]]:
    out: dict[str, dict[str, Any]] = {}
    for entry in raw["fixtures"]:
        name = entry["name"]
        if name in out:
            raise OracleMismatch(f"duplicate fixture answer {name!r}")
        answer: dict[str, Any] = {
            "facts": sorted(
                (pred, tuple(args), Fraction(conf))
                for pred, args, conf in entry["facts"]
            ),
            "derived": sorted((pred, tuple(args)) for pred, args in entry["derived"]),
            "steps": int(entry["steps"]),
            "rules_fired": int(entry["rules_fired"]),
            "complete": bool(entry["complete"]),
        }
        served = entry.get("served")
        if served is not None:
            answer["served"] = {
                "facts": sorted(
                    (pred, tuple(args), Fraction(conf))
                    for pred, args, conf in served["facts"]
                ),
                "derived": sorted(
                    (pred, tuple(args)) for pred, args in served["derived"]
                ),
                "steps": int(served["steps"]),
                "rules_fired": int(served["rules_fired"]),
                "complete": bool(served["complete"]),
            }
        out[name] = answer
    return out


def compare_answers(
    lean: dict[str, Any], rust: dict[str, Any], *, require_served: bool = True
) -> None:
    """The differential check: engine and model agree exactly on every
    fixture (sorted fact set with confidences, derived set, step
    accounting, completeness). A mismatch names the fixture. Fixtures the
    Rust harness marks TTL-faithful ALSO carry the served entry point's
    (`rules::run_rule_reasoning`) answer, which must equal the model's
    answer on the same fixture; the served universe is never empty when
    the check requires it (a widening that dropped every served fixture
    would pass vacuously) — a model-vs-model run (the determinism check)
    carries no served entries and passes `require_served=False`."""
    left = _canonical_answers(lean)
    right = _canonical_answers(rust)
    if set(left) != set(right):
        raise OracleMismatch(
            f"fixture sets differ: model-only {sorted(set(left) - set(right))}, "
            f"engine-only {sorted(set(right) - set(left))}"
        )
    served_count = 0
    for name in sorted(left):
        model, engine = left[name], right[name]
        for field in ("facts", "derived", "steps", "rules_fired", "complete"):
            if model[field] != engine[field]:
                raise OracleMismatch(
                    f"fixture {name!r}: {field} differs\n"
                    f"  model:  {model[field]}\n"
                    f"  engine: {engine[field]}"
                )
        if "served" in engine:
            served_count += 1
            served = engine["served"]
            for field in ("facts", "derived", "steps", "rules_fired", "complete"):
                if model[field] != served[field]:
                    raise OracleMismatch(
                        f"fixture {name!r}: served entry point differs from the "
                        f"model on {field}\n"
                        f"  model:  {model[field]}\n"
                        f"  served: {served[field]}"
                    )
    if served_count == 0 and require_served:
        raise OracleMismatch(
            "no fixture carries the served entry point's answer: the served "
            "binding would be vacuous (every fixture was filtered out as not "
            "TTL-faithful)"
        )


def check_model_against_reference(
    answers: dict[str, Any], fixtures: Sequence[Fixture]
) -> None:
    """The model evaluator's answer set equals the reference semantics'
    atom set on every fixture (the runs all complete: the reference is the
    least fixpoint, the completed run states exactly it)."""
    canonical = _canonical_answers(answers)
    for fx in fixtures:
        reference = reference_atoms(fx)
        model_keys = {(pred, args) for pred, args, _conf in canonical[fx.name]["facts"]}
        if model_keys != reference:
            missing = sorted(reference - model_keys)
            extra = sorted(model_keys - reference)
            raise FormalCheckFailed(
                f"fixture {fx.name}: model answers diverge from the "
                f"reference semantics (missing {missing[:3]}, "
                f"extra {extra[:3]})"
            )
        if not canonical[fx.name]["complete"]:
            raise FormalCheckFailed(
                f"fixture {fx.name}: the reference saturates but the model "
                "run reports incomplete"
            )


# ── CLI ─────────────────────────────────────────────────────────────────────


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description=__doc__.splitlines()[0] if __doc__ else None
    )
    sub = parser.add_subparsers(dest="command", required=True)
    gen = sub.add_parser("generate", help="emit the fixture file")
    gen.add_argument("--seed", type=int, default=20261213)
    gen.add_argument("--count", type=int, default=200)
    gen.add_argument("--write", action="store_true")
    sub.add_parser("check", help="determinism + model vs reference")
    cmp_ = sub.add_parser("compare", help="model vs Rust answers")
    cmp_.add_argument("--rust", required=True, type=Path)
    sub.add_parser("time", help="model run, wall clock printed")
    args = parser.parse_args(argv)

    if args.command == "generate":
        text = emit_fixtures(generate(args.seed, args.count))
        if args.write:
            FIXTURES_PATH.parent.mkdir(parents=True, exist_ok=True)
            FIXTURES_PATH.write_text(text)
            print(f"wrote {FIXTURES_PATH}")
        else:
            sys.stdout.write(text)
        return 0

    if args.command == "time":
        answers, elapsed = time_lean_oracle(build_if_missing=True)
        print(
            json.dumps(
                {"seconds": round(elapsed, 3), "fixtures": len(answers["fixtures"])}
            )
        )
        return 0

    if args.command == "check":
        if not regeneration_matches():
            print("FIXTURE DRIFT: regenerate with `generate --write`", file=sys.stderr)
            return 1
        try:
            answers = run_lean_oracle(build_if_missing=True)
        except RuntimeError as exc:
            print(f"MODEL CHECK UNAVAILABLE: {exc}", file=sys.stderr)
            return 1
        fixtures = load_fixtures()
        try:
            check_model_against_reference(answers, fixtures)
        except FormalCheckFailed as exc:
            print(f"{exc.code}: {exc}", file=sys.stderr)
            return 1
        print(f"check ok: {len(fixtures)} fixtures agree with the reference semantics")
        return 0

    if args.command == "compare":
        try:
            lean, elapsed = time_lean_oracle(build_if_missing=True)
        except RuntimeError as exc:
            print(f"MODEL CHECK UNAVAILABLE: {exc}", file=sys.stderr)
            return 1
        rust = json.loads(args.rust.read_text())
        try:
            compare_answers(lean, rust)
        except OracleMismatch as exc:
            print(f"{exc.code}: {exc}", file=sys.stderr)
            return 1
        print(
            f"oracle ok: engine and model agree on every fixture "
            f"(model side {elapsed:.3f}s)"
        )
        return 0
    return 1


if __name__ == "__main__":
    raise SystemExit(main())
