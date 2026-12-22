"""One place decides what a request sees of a row (MEDULLA-IDENTITY-R944).

`row_sight` of the read authority and the copies its `filter_view` narrows take the
row rules, the tenant and the markings together. A direct call of the rules of the
isolation layer knows no request, so it can hold no marking. Every place that makes
one is named here with the reason why it is right.
"""

from __future__ import annotations

import re
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]
DIRECT = re.compile(
    r"(?:isolation|rls|layer|store)\s*(?:\(\)\s*)?\.\s*"
    r"(filter_view|filter_view_holding|can_see_node|can_see_row|reads_content)\("
)
#: The rule itself.
RULE = "crates/medulla-isolation/"
CLOSED = (
    "it reads without marked rows, for a holder too: its result outlives the request"
)
PLACES: dict[str, str] = {
    "crates/medulla-server-api-knob-config/src/carrier.rs": "the one authority",
    "crates/medulla-server-api-knob-config/src/row_sight.rs": "without an authority",
    "crates/medulla-h-admin-content/src/knowledge_bundle.rs": CLOSED,
    "crates/medulla-h-decide-base/src/decide/stat_support.rs": CLOSED,
    "crates/medulla-h-decide/src/decide/execution_answer.rs": CLOSED,
    "crates/medulla-h-jobs-executor-quality/src/jobs/executor_quality.rs": CLOSED,
    "crates/medulla-h-decide-base/src/decide/stat_vectors.rs": CLOSED,
    "crates/medulla-h-decide/src/decide/skill_telemetry.rs": CLOSED,
    "crates/medulla-h-graph-ops/src/graph_ops/retrieval_feedback.rs": CLOSED,
    "crates/medulla-server-router-arms-request-boundary/src/dispatch/router/"
    "submit_changeset.rs": CLOSED,
    "crates/medulla-h-query-read/src/query/freshness_feed.rs": "with the markings held",
    "crates/medulla-epistemic/src/redact.rs": "nodes of a narrowed view",
    "crates/medulla-pyengine/src/authority.rs": "a marked row is withheld",
}


def _production(text: str) -> str:
    """The source without its test modules and comments."""
    text = re.split(
        r"\n#\[cfg\((?:all\()?test\b[^\n]*\n(?:#\[[^\n]*\]\n|//[^\n]*\n)*mod \w+ \{",
        text,
    )[0]
    return re.sub(r"//[^\n]*", "", text)


def _direct_calls() -> dict[str, set[str]]:
    calls: dict[str, set[str]] = {}
    for path in sorted((ROOT / "crates").glob("*/src/**/*.rs")):
        name = path.relative_to(ROOT).as_posix()
        if name.startswith(RULE) or "test" in path.stem or "-tests/" in name:
            continue
        found = set(DIRECT.findall(_production(path.read_text(encoding="utf-8"))))
        if found:
            calls[name] = found
    return calls


@pytest.mark.spec("MEDULLA-IDENTITY-R944")
def test_no_served_code_asks_the_row_rules_without_the_request() -> None:
    """A new direct call is refused, and a reason without a call is removed."""
    calls = _direct_calls()
    assert set(calls) == set(PLACES), calls


@pytest.mark.spec("MEDULLA-IDENTITY-R944")
def test_the_scan_finds_a_direct_call() -> None:
    """A direct call over two lines counts, one in a comment or a test does not."""
    assert DIRECT.search("guard\n    .isolation\n    .filter_view(caller, &mut view)")
    assert not DIRECT.search("authority.filter_view(&mut view)")
    text = "// isolation.can_see_row(\n#[cfg(test)]\nmod tests { isolation.can_see_row("
    assert not DIRECT.search(_production("\n" + text))
