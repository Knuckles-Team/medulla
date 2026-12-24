"""One place decides what a request sees of a row (MEDULLA-IDENTITY-R944).

`row_sight` of the read authority and the copies its `filter_view` narrows take the
row rules, the principal, the tenant and the markings together. A direct call of the
rules of the isolation layer knows no request, so it can hold no marking and name no
principal. Every place that makes one is named here with the reason why it is right.
"""

from __future__ import annotations

import re
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]
DIRECT = re.compile(
    r"(?:isolation|rls|layer|store)\s*(?:\(\)\s*)?\.\s*"
    r"(filter_view|filter_view_holding|can_see_node|can_see_row|admits_row|reads_content)\("
)
#: The rule itself.
RULE = "crates/medulla-isolation/"
CLOSED = (
    "it reads without marked rows, for a holder too, and without the rows a principal "
    "keeps to itself: its result outlives the request"
)
PLACES: dict[str, str] = {
    "crates/medulla-server-api-knob-config/src/carrier.rs": "the one authority",
    "crates/medulla-server-api-knob-config/src/row_sight.rs": "without an authority",
    "crates/medulla-h-jobs-executor-quality/src/jobs/executor_quality.rs": CLOSED,
    "crates/medulla-server-router-arms-request-boundary/src/dispatch/router/"
    "submit_changeset.rs": CLOSED,
    "crates/medulla-pyengine/src/authority.rs": "a marked row is withheld",
}

#: A decision takes the whole graph here, for what it tells no row of. Every other read
#: of a decision goes through `topology_read::rows_core`.
WHOLE_GRAPH = re.compile(r"\btopology_read::graph_core\(")
WHOLE: dict[str, str] = {
    f"crates/medulla-h-decide-{path}.rs": reason
    for path, reason in {
        "learning/src/decide/stat_memory_change": "the head of a memory record",
        "runlog/src/decide/assemble": "the schema and the version",
        "families/src/decide/family/task_context": "narrowed by the caller there",
        "base/src/decide/stat_load_set": "the version",
        "base/src/decide/stat_designation": "a pointer of the tenant, the schema",
        "base/src/decide/stat_usage_guidance": "the version",
    }.items()
}


def _production(text: str) -> str:
    """The source without its test modules and comments."""
    text = re.split(
        r"\n#\[cfg\((?:all\()?test\b[^\n]*\n(?:#\[[^\n]*\]\n|//[^\n]*\n)*mod \w+ \{",
        text,
    )[0]
    return re.sub(r"//[^\n]*", "", text)


def _calls(pattern: re.Pattern[str]) -> dict[str, set[str]]:
    calls: dict[str, set[str]] = {}
    for path in sorted((ROOT / "crates").glob("*/src/**/*.rs")):
        name = path.relative_to(ROOT).as_posix()
        if name.startswith(RULE) or "test" in path.stem or "-tests/" in name:
            continue
        found = set(pattern.findall(_production(path.read_text(encoding="utf-8"))))
        if found:
            calls[name] = found
    return calls


@pytest.mark.spec("MEDULLA-IDENTITY-R944")
def test_no_served_code_asks_the_row_rules_without_the_request() -> None:
    """A new direct call is refused, and a reason without a call is removed."""
    calls = _calls(DIRECT)
    assert set(calls) == set(PLACES), calls


@pytest.mark.spec("MEDULLA-IDENTITY-R944")
def test_the_scan_finds_a_direct_call() -> None:
    """A direct call over two lines counts, one in a comment or a test does not."""
    assert DIRECT.search("guard\n    .isolation\n    .filter_view(caller, &mut view)")
    assert not DIRECT.search("authority.filter_view(&mut view)")
    assert DIRECT.search("self.isolation.admits_row(caller, row)")
    text = "// isolation.can_see_row(\n#[cfg(test)]\nmod tests { isolation.can_see_row("
    assert not DIRECT.search(_production("\n" + text))


@pytest.mark.spec("MEDULLA-IDENTITY-R944")
def test_a_decision_reads_the_whole_graph_only_where_it_is_stated() -> None:
    assert set(_calls(WHOLE_GRAPH)) == set(WHOLE)
