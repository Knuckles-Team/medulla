"""MEDULLA-CONTRACT-R075.4: no check runs in two jobs of one event."""

from __future__ import annotations

import ast
import re
from pathlib import Path

import pytest
import yaml

pytestmark = pytest.mark.no_engine

WORKFLOW = Path(__file__).resolve().parents[1] / ".github/workflows/ci.yml"
LIGHT_GATES = "medulla_light_gates.yml"
EVENTS = (
    ("pull_request", "refs/pull/1/merge"),
    ("push", "refs/heads/main"),
    ("schedule", "refs/heads/main"),
    ("workflow_dispatch", "refs/heads/main"),
)


def _truth(expression: str, event: str, ref: str) -> bool:
    """Evaluate a workflow `if` for one event; any other comparison is assumed true."""
    text = expression.strip()
    if text.startswith("${{") and text.endswith("}}"):
        text = text[3:-2]
    text = re.sub(
        r"startsWith\(github\.ref, '([^']*)'\)",
        lambda m: str(ref.startswith(m[1])),
        text,
    )
    text = re.sub(
        r"github\.event_name (==|!=) '([^']*)'",
        lambda m: str((event == m[2]) == (m[1] == "==")),
        text,
    )
    text = re.sub(
        r"github\.ref (==|!=) '([^']*)'",
        lambda m: str((ref == m[2]) == (m[1] == "==")),
        text,
    )
    text = re.sub(r"[\w.\-]+(\([^)]*\))? (==|!=) '[^']*'", "True", text)
    text = text.replace("!cancelled()", "True").replace("always()", "True")
    text = text.replace("&&", " and ").replace("||", " or ").replace("!", " not ")
    try:
        return _evaluate(ast.parse(text.strip(), mode="eval").body)
    except SyntaxError:
        return True  # a condition on job state: assume the job runs


def _evaluate(node: ast.expr) -> bool:
    """Evaluate `and`, `or`, `not` over True and False; anything else is true."""
    if isinstance(node, ast.Constant):
        return bool(node.value)
    if isinstance(node, ast.Name) and node.id in ("True", "False"):
        return node.id == "True"
    if isinstance(node, ast.UnaryOp) and isinstance(node.op, ast.Not):
        return not _evaluate(node.operand)
    if isinstance(node, ast.BoolOp):
        values = [_evaluate(v) for v in node.values]
        return all(values) if isinstance(node.op, ast.And) else any(values)
    return True  # any other expression is assumed true, so a repeat is never hidden


def _runs(event: str, ref: str) -> dict[str, list[str]]:
    """Which jobs run each tracked check for one event."""
    jobs = yaml.safe_load(WORKFLOW.read_text(encoding="utf-8"))["jobs"]
    found: dict[str, list[str]] = {"xtask checks": [], "commit-stage pre-commit": []}
    for name, job in jobs.items():
        if not _truth(str(job.get("if", "True")), event, ref):
            continue
        if LIGHT_GATES in str(job.get("uses", "")):
            found["commit-stage pre-commit"].append(name)
        for step in job.get("steps", []):
            if not _truth(str(step.get("if", "True")), event, ref):
                continue
            run = step.get("run", "")
            if "xtask checks" in run:
                found["xtask checks"].append(name)
            if (
                re.search(r"pre-commit run [^\n]*--from-ref", run)
                and "--hook-stage" not in run
            ):
                found["commit-stage pre-commit"].append(name)
    return found


@pytest.mark.spec("MEDULLA-CONTRACT-R075.4")
def test_each_check_runs_in_one_job_per_event() -> None:
    for event, ref in EVENTS:
        for check, jobs in _runs(event, ref).items():
            assert len(jobs) <= 1, f"{check} runs in {jobs} on {event}"
    assert _runs("pull_request", "refs/pull/1/merge")["commit-stage pre-commit"] == [
        "ci-lint"
    ]
    assert _runs("push", "refs/heads/main")["commit-stage pre-commit"] == [
        "light-gates"
    ]
    assert _runs("push", "refs/heads/main")["xtask checks"] == ["ci-checks"]
    assert _runs("schedule", "refs/heads/main")["xtask checks"] == ["gates"]
