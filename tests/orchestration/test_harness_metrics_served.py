"""MEDULLA-ORCH-VOCAB-R010.1 to R010.5 served harness metric statements: the
run-trace fixtures are ingested through ``add_node`` and every statement of
``HARNESS_QUERIES`` runs through the served ``Method::Uql`` path."""

from __future__ import annotations

import json
from pathlib import Path

import pytest

FIXTURES = (
    Path(__file__).resolve().parents[2]
    / "crates"
    / "medulla-core"
    / "tests"
    / "fixtures"
    / "run_traces.json"
)


def _ingest(client, traces: list[dict] | None = None) -> None:
    for trace in traces or json.loads(FIXTURES.read_text())["traces"]:
        props = {key: value for key, value in trace.items() if key != "id"}
        props["node_type"] = "RunTrace"
        client.nodes.add(trace["id"], props)


def _by_group(result: dict) -> dict[str, dict]:
    assert result["kind"] == "rows"
    return {row["id"]: row["channels"] for row in result["rows"]}


@pytest.mark.spec("MEDULLA-ORCH-VOCAB-R010.1")
def test_success_rate_per_model_and_task_class(clean_graph):
    _ingest(clean_graph)
    groups = _by_group(clean_graph.query.uql("harness_success_rate"))
    assert groups["model-a|shell-task"]["success_rate"] == pytest.approx(0.5)
    assert groups["model-a|edit-task"]["success_rate"] == pytest.approx(0.0)
    assert groups["model-b|shell-task"]["success_rate"] == pytest.approx(0.0)
    assert groups["model-b|edit-task"]["total"] == 1
    # A group with no trace has no row.
    assert "model-b|other-task" not in groups


@pytest.mark.spec("MEDULLA-ORCH-VOCAB-R010.2")
def test_cost_per_solved_task_abstains_without_solved_trace(clean_graph):
    _ingest(clean_graph)
    result = clean_graph.query.uql("harness_cost_per_solved_task")
    groups = _by_group(result)
    # model-a / shell-task / config-1 solved one trace; both of its traces cost.
    assert groups["model-a|shell-task|config-1"][
        "cost_per_solved_task"
    ] == pytest.approx(0.352)
    # No solved trace: abstained with the reason, never a zero cost.
    assert groups["model-b|shell-task|config-2"]["cost_per_solved_task"] is None
    assert any("NO_SOLVED_TRACE" in warning for warning in result["warnings"])


@pytest.mark.spec("MEDULLA-ORCH-VOCAB-R010.3")
def test_overflow_rate_counts_only_context_overflow(clean_graph):
    _ingest(clean_graph)
    groups = _by_group(clean_graph.query.uql("harness_overflow_rate"))
    assert groups["model-a|shell-task"]["overflow_rate"] == pytest.approx(0.5)
    assert groups["model-a|edit-task"]["overflow"] == 1
    # stuck, step_budget and error count in the denominator only.
    assert groups["model-b|shell-task"]["overflow_rate"] == pytest.approx(0.0)
    assert groups["model-b|edit-task"]["overflow_rate"] == pytest.approx(0.0)


@pytest.mark.spec("MEDULLA-ORCH-VOCAB-R010.4")
def test_mean_peak_ratio_per_model_and_task_class(clean_graph):
    _ingest(clean_graph)
    groups = _by_group(clean_graph.query.uql("harness_mean_peak_ratio"))
    assert groups["model-a|shell-task"]["mean_peak_ratio"] == pytest.approx(
        (6200 / 8000 + 1.0) / 2
    )
    assert groups["model-b|edit-task"]["mean_peak_ratio"] == pytest.approx(7400 / 8000)
    # A zero budget is excluded and counted, not divided.
    clean_graph.nodes.add(
        "trace-zero-budget",
        {
            "node_type": "RunTrace",
            "status": "failed",
            "terminationReason": "error",
            "peakContextTokens": 0,
            "contextBudgetTokens": 0,
            "runModel": "model-z",
            "runTaskClass": "shell-task",
        },
    )
    zero = _by_group(clean_graph.query.uql("harness_mean_peak_ratio"))
    assert zero["model-z|shell-task"]["excluded"] == 1
    assert zero["model-z|shell-task"]["mean_peak_ratio"] is None


@pytest.mark.spec("MEDULLA-ORCH-VOCAB-R010.5")
def test_mechanism_counts_per_config(clean_graph):
    _ingest(clean_graph)
    groups = _by_group(clean_graph.query.uql("harness_mechanism_counts"))
    # model-b / config-2: stuck (1, 0, 20, 19) and step_budget (2, 1, 40, 38).
    assert groups["model-b|config-2"] == {
        "mean_elision_count": pytest.approx(1.5),
        "mean_summarization_count": pytest.approx(0.5),
        "mean_turn_count": pytest.approx(30.0),
        "mean_tool_call_count": pytest.approx(28.5),
    }
    # A missing counter is excluded from its own mean only.
    clean_graph.nodes.add(
        "trace-partial",
        {
            "node_type": "RunTrace",
            "status": "failed",
            "terminationReason": "error",
            "turnCount": 4,
            "runModel": "model-p",
            "appliedHarnessConfig": "config-p",
        },
    )
    partial = _by_group(clean_graph.query.uql("harness_mechanism_counts"))
    assert partial["model-p|config-p"]["mean_turn_count"] == pytest.approx(4.0)
    assert partial["model-p|config-p"]["mean_elision_count"] is None


@pytest.mark.spec("MEDULLA-ORCH-VOCAB-R010.6")
def test_config_evidence_marks_insufficient_trace_counts(clean_graph):
    _ingest(clean_graph)
    result = clean_graph.query.uql(
        "harness_config_evidence",
        {"model_ref": "model-a", "task_class": "shell-task", "min_traces": 5},
    )
    assert result["kind"] == "rows"
    rows = {row["id"]: row for row in result["rows"]}
    # Only model-a / shell-task traces are in scope: one configuration, two traces.
    assert list(rows) == ["config-1"]
    row = rows["config-1"]
    assert json.loads(row["provenance"]["trace_ids"]) == [
        "trace-context-overflow",
        "trace-final-answer",
    ]
    assert row["provenance"]["sufficiency"] == "insufficient"
    assert row["channels"]["solved"] == 1
    assert row["channels"]["total"] == 2
    assert row["channels"]["cost_per_solved_task"] == pytest.approx(0.352)

    # A threshold below the bound is refused.
    with pytest.raises(
        Exception, match=r"\$min_traces must be an integer in \[5, 1000\]"
    ):
        clean_graph.query.uql(
            "harness_config_evidence",
            {"model_ref": "model-a", "task_class": "shell-task", "min_traces": 2},
        )


def _ingest_tool_calls(client) -> None:
    _ingest(client)
    for call in json.loads(FIXTURES.read_text())["tool_calls"]:
        props = {key: value for key, value in call.items() if key not in ("id", "run")}
        props["node_type"] = "ToolCall"
        client.nodes.add(call["id"], props)
        client.edges.add(call["run"], call["id"], {"relationship": "hasToolCall"})


@pytest.mark.spec("MEDULLA-ORCH-VOCAB-R818")
def test_tool_call_page_pages_newest_first_without_values(clean_graph):
    # A tenant with no tool calls returns no rows.
    empty = clean_graph.query.uql("tool_call_page")
    assert empty["kind"] == "rows" and empty["rows"] == []

    _ingest_tool_calls(clean_graph)
    first = clean_graph.query.uql("tool_call_page", {"limit": 2})
    assert [row["id"] for row in first["rows"]] == ["call:fixture-3", "call:fixture-2"]
    newest = first["rows"][0]["provenance"]
    assert newest["run"] == "trace-stuck"
    assert newest["tool"] == "fetch" and newest["server"] == "web"
    assert newest["outcome"] == "error" and newest["duration_ms"] == "900"
    assert newest["sandboxed"] == "true" and newest["observed_at"] == "3000"
    assert first["columns"] == [
        "cursor",
        "run",
        "step",
        "tool",
        "server",
        "outcome",
        "duration_ms",
        "sandboxed",
        "observed_at",
    ]

    cursor = first["rows"][-1]["provenance"]["cursor"]
    rest = clean_graph.query.uql("tool_call_page", {"after": cursor})
    assert [row["id"] for row in rest["rows"]] == ["call:fixture-1"]

    # A row never holds an argument or a result value, only the named columns.
    assert "sha256" not in json.dumps(first) + json.dumps(rest)

    # An unknown cursor refuses INVALID_ARGUMENT.
    with pytest.raises(Exception, match="INVALID_ARGUMENT"):
        clean_graph.query.uql("tool_call_page", {"after": "not-a-cursor"})
