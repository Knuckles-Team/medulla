"""Bound tests of the implementation-ready row checker (MEDULLA-CONTRACT-R097)."""

from __future__ import annotations

import importlib.util
import json
from pathlib import Path

import pytest

SCRIPT = Path(__file__).resolve().parent.parent / "scripts" / "check_row_readiness.py"
SPEC = importlib.util.spec_from_file_location("check_row_readiness", SCRIPT)
assert SPEC is not None and SPEC.loader is not None
checker = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(checker)

ROW_ID = "FIXTURE-AREA-R001"
CARD = [
    "Files: `crates/demo/src/lib.rs`, new: `crates/demo/src/extra.rs`.",
    "Types: `pub fn demo(input: &Input) -> Result<Output, DemoError>`.",
    "Wire: n/a: the row adds no served method. Wire change: no.",
    "Refusal triggers: DEMO_REFUSED: the input holds more than 64 items "
    "(declared in `crates/demo/src/error.rs`).",
    "Machine: n/a: the row keeps no lifecycle state.",
    "Storage: n/a: the row writes nothing to disk. Migration: none.",
    "Flags: n/a: the row has no feature flag and ships in every profile.",
    "Semantics: concurrency is none; idempotency holds because the same input "
    "gives the same output; durability is not involved.",
    "Limits: at most 64 items per call; the 65th item refuses.",
    "Observability: n/a: the row emits no metric or event.",
    "Security: needs the scope `demo:run`; the call reads only the caller tenant.",
    "Out of scope: batching, which FIXTURE-AREA-R002 owns.",
    "Docs: n/a: no document changes with this row.",
    "Accept: `cargo test -p demo --features full demo_refuses`.",
]
ENTRY = [
    "Tests: `tests/test_demo.py::test_demo_refuses`.",
    "Fixture: the file `tests/data/demo.json`.",
    "Asserts: the response holds 64 items and no refusal.",
    "Negative: 65 items refuse DEMO_REFUSED.",
]
REQ = (
    "**Run the demo.** Trigger: When a caller submits items. "
    "Outcome: The demo returns one output per item. "
    "Refuses: DEMO_REFUSED. Caller chain: the served method calls `demo`. "
    "Shape: one function in `lib.rs`. Depends: none."
)


def build(
    tmp: Path,
    card=CARD,
    entry=ENTRY,
    req=REQ,
    verify="`tests/test_demo.py::test_demo_refuses`",
) -> Path:
    spec = tmp / "specs" / "area"
    spec.mkdir(parents=True)
    (tmp / "crates/demo/src").mkdir(parents=True)
    (tmp / "crates/demo/src/lib.rs").write_text("// demo\n", encoding="utf-8")
    (tmp / "tests").mkdir()
    (tmp / "tests/test_demo.py").write_text("# demo\n", encoding="utf-8")
    (spec / "requirements.md").write_text(
        f"| ID | Requirement | Verification |\n|---|---|---|\n"
        f"| `{ROW_ID}` | {req} | {verify} |\n",
        encoding="utf-8",
    )
    task = f"- [ ] T001 {ROW_ID} Run the demo.\n" + "".join(f"  - {c}\n" for c in card)
    (spec / "tasks.md").write_text(task, encoding="utf-8")
    ts = (
        f"- `{ROW_ID}`: `tests/test_demo.py::test_demo_refuses` proves the row.\n"
        + "".join(f"  - {e}\n" for e in entry)
    )
    (spec / "test-spec.md").write_text(ts, encoding="utf-8")
    return tmp


def run(tmp: Path, capsys) -> tuple[int, dict]:
    code = checker.main(["--root", str(tmp), "--scope", "all", "--format", "json"])
    return code, json.loads(capsys.readouterr().out)


def missing(report: dict) -> list[str]:
    return [m.split(":")[0] for m in report["specs"]["area"][ROW_ID]["missing"]]


# spec: MEDULLA-CONTRACT-R097
@pytest.mark.no_engine
@pytest.mark.spec("MEDULLA-CONTRACT-R097")
def test_a_ready_row_passes_and_each_missing_element_is_reported(tmp_path, capsys):
    build(tmp_path)
    code, report = run(tmp_path, capsys)
    assert missing(report) == []
    assert code == 0 and report["ready"] == report["total"] == 1

    labels = {
        "E01-files": "Files:",
        "E02-types": "Types:",
        "E03-wire": "Wire:",
        "E04-refusals": "Refusal triggers:",
        "E05-machine": "Machine:",
        "E06-storage": "Storage:",
        "E07-flags": "Flags:",
        "E08-semantics": "Semantics:",
        "E09-limits": "Limits:",
        "E10-observability": "Observability:",
        "E11-security": "Security:",
        "E13-out-of-scope": "Out of scope:",
        "E16-docs": "Docs:",
        "E15-accept": "Accept:",
    }
    for code_name, label in labels.items():
        tmp = tmp_path / code_name
        card = [c for c in CARD if not c.startswith(label)]
        build(tmp, card=card)
        rc, report = run(tmp, capsys)
        assert code_name in missing(report), code_name
        assert rc == 1


# spec: MEDULLA-CONTRACT-R097
@pytest.mark.no_engine
@pytest.mark.spec("MEDULLA-CONTRACT-R097")
def test_a_vague_phrase_a_missing_path_and_a_missing_code_location_are_reported(
    tmp_path, capsys
):
    vague = [
        c.replace("at most 64 items per call", "as appropriate for 64 items per call")
        for c in CARD
    ]
    build(tmp_path / "vague", card=vague)
    rc, report = run(tmp_path / "vague", capsys)
    assert "E17-vague" in missing(report) and rc == 1

    absent = [
        c.replace("`crates/demo/src/lib.rs`", "`crates/demo/src/gone.rs`") for c in CARD
    ]
    build(tmp_path / "path", card=absent)
    rc, report = run(tmp_path / "path", capsys)
    assert "E01-files" in missing(report) and rc == 1

    nolocation = [
        c.replace(" (declared in `crates/demo/src/error.rs`)", "") for c in CARD
    ]
    build(tmp_path / "loc", card=nolocation)
    rc, report = run(tmp_path / "loc", capsys)
    assert "E04-refusals" in missing(report) and rc == 1

    notest = build(tmp_path / "test", verify="none")
    (notest / "specs/area/test-spec.md").write_text(
        f"- `{ROW_ID}`: nothing yet.\n", encoding="utf-8"
    )
    rc, report = run(notest, capsys)
    assert "E14-tests" in missing(report) and rc == 1
