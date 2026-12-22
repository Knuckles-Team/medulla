"""Every kind of work item that the engine names is one that it admits.

spec: MEDULLA-UNIFIED-DATA-PLANE-R766
"""

from __future__ import annotations

import re
from collections.abc import Iterator
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CRATES = ROOT / "crates"
REGISTRY = CRATES / "medulla-work-types/src/work_item_kind.rs"
TEST_FILE = re.compile(r"(^|[/_-])tests?([/_.-]|$)|test_support|fixture")
SUBMIT = re.compile(r"\bSubmitWorkItemRequest \{\n(?P<body>.*?)\n\s*\}", re.DOTALL)
KIND_FIELD = re.compile(r"^\s*kind: (?P<source>.+),$", re.MULTILINE)
# A row counts as a work item here when the same file reads its node type.
READS_WORK_ITEMS = re.compile(r'"WorkItem"|SubmitWorkItemRequest|WorkItemView')
KIND_CHECK = re.compile(
    r'(?:property_string\(\s*\w+,\s*"kind",?\s*\)|\b(?:request|item|child|work|view)\.kind'
    r"(?:\.as_str\(\))?)\s*(?:==|!=)\s*(?P<source>[^\n{;)&|]+)"
)
PREFIX_CHECK = re.compile(r'\.kind\.starts_with\("(?P<prefix>[^"]+)"\)')

# Where the kind of a submit that the engine builds comes from.
CALLER = "the caller names it, and the submit checks it"
SOURCES = {
    "gap.work.kind.clone()": CALLER,
    "request.kind.clone()": CALLER,
    "candidate.stage.work_kind().into()": "WorkItemKind",
}
WORK_ITEM_KIND = "medulla_work_types::work_item_kind::WorkItemKind"
# Where the kind that a stored work item is compared with comes from.
CHECKS = {
    "work_item_kind_name(expected_kind": "WorkItemKind",
    "kind": "the caller names it to list its own items",
    "work_item_kind_name(DevelopmentLaneWorkItemKind::Lifecycle": "WorkItemKind",
    "work_item_kind_name(DevelopmentLaneWorkItemKind::Cleanup": "WorkItemKind",
    f"{WORK_ITEM_KIND}::AgentTurn.as_str(": "WorkItemKind",
    "PENDING_CALL_KIND": "the kind of a control lease",
}


def _admitted() -> set[str]:
    return set(re.findall(r'#\[serde\(rename = "([^"]+)"\)\]', REGISTRY.read_text()))


def _engine_sources() -> Iterator[tuple[str, str]]:
    for path in sorted(CRATES.glob("*/src/**/*.rs")):
        name = path.relative_to(CRATES).as_posix()
        if TEST_FILE.search(name) or path == REGISTRY:
            continue
        yield name, re.split(r"#\[cfg\(test\)\]\s*mod ", path.read_text())[0]


def test_every_submit_that_the_engine_builds_has_a_known_source_of_its_kind():
    found = {}
    for name, text in _engine_sources():
        for submit in SUBMIT.finditer(text):
            kind = KIND_FIELD.search(submit["body"])
            if kind:
                found[kind["source"]] = name
    assert set(found) == set(SOURCES), found


def test_every_kind_that_the_engine_asks_for_is_admitted():
    admitted = _admitted()
    unknown, seen = [], set()
    for name, text in _engine_sources():
        if not READS_WORK_ITEMS.search(text):
            continue
        for check in KIND_CHECK.finditer(text):
            source = check["source"].strip()
            seen.add(source)
            literal = source.strip('"')
            if source not in CHECKS and literal not in admitted:
                unknown.append((name, source))
        for check in PREFIX_CHECK.finditer(text):
            if not any(kind.startswith(check["prefix"]) for kind in admitted):
                unknown.append((name, check["prefix"]))
    assert not unknown
    assert set(CHECKS) <= seen, "a check is gone: remove it here"


def test_the_names_that_the_engine_uses_come_from_the_list():
    lanes = CRATES / "medulla-lane-store/src/redb_store/development_lane"
    lane = lanes / "reserve_support.rs"
    stage = CRATES / "medulla-compute/src/parser/enrichment_admission.rs"
    protocol = (CRATES / "medulla-protocol-types/src/protocol.rs").read_text()
    names = re.search(r"fn work_item_kind_name.*?\n}", lane.read_text(), re.DOTALL)
    stages = re.search(r"fn work_kind.*?\n    }", stage.read_text(), re.DOTALL)
    assert names and '"' not in names[0]
    assert stages and '"' not in stages[0]
    for kind in ("LaneLifecycle", "LaneCleanup"):
        assert f"WorkItemKind::{kind}.as_str()" in protocol
