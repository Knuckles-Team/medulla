"""MEDULLA-DECISION-ENGINE-R178: decision-budget bench and workflow wiring.

The regression check is `cargo xtask decide-budgets` (tests in tools/xtask)."""

from __future__ import annotations

import json
import math
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def _question_kinds() -> set[str]:
    # The enum lives in medulla-decision-statistical-types since the
    # MEDULLA-CONTRACT-R067.2 split of medulla-decision-types (584439eb3e);
    # no re-export keeps the old path.
    source = (
        ROOT
        / (
            "crates/medulla-decision-statistical-types"
            "/src/decision/statistical/question_kind.rs"
        )
    ).read_text(encoding="utf-8")
    body = source.split("pub enum QuestionKind {", 1)[1].split("\n}", 1)[0]
    variants = re.findall(r"^\s+([A-Z]\w*),\s*$", body, flags=re.MULTILINE)
    return {re.sub(r"(?<!^)([A-Z])", r"_\1", v).lower() for v in variants}


def test_bench_groups_cover_every_family() -> None:
    # spec: MEDULLA-DECISION-ENGINE-R178.1
    bench = (ROOT / "benches/decide_budgets.rs").read_text(encoding="utf-8")
    arms = dict(re.findall(r'QuestionKind::(\w+) => "(\w+)",', bench))
    listed = set(re.findall(r"^\s+QuestionKind::(\w+),\s*$", bench, flags=re.MULTILINE))
    kinds = _question_kinds()
    assert kinds, "no QuestionKind variants parsed"
    assert set(arms.values()) == kinds
    assert listed == set(arms), "FAMILIES must list every named family"
    assert 'format!("decide/{}", family_name(*kind))' in bench
    cargo = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    assert 'name = "decide_budgets"' in cargo


def test_workflow_invokes_the_check() -> None:
    # spec: MEDULLA-DECISION-ENGINE-R178.3
    workflow = (ROOT / ".github/workflows/nightly-decide-budgets.yml").read_text(
        encoding="utf-8"
    )
    assert 'cron: "0 3 * * *"' in workflow
    assert "refs/heads/main" in workflow
    assert "--bench decide_budgets" in workflow
    # e80b193b51 moved the nightly report under target-isolated so the budget
    # runs and the release build do not share a target directory.
    assert (
        "cargo --locked xtask decide-budgets target-isolated/decide-budgets.json"
        in workflow
    )
    assert "upload-artifact" in workflow


def test_media_facts_bench_is_registered_and_nightly() -> None:
    # spec: MEDULLA-DECISION-ENGINE-R050.3
    bench = (ROOT / "benches/media_facts.rs").read_text(encoding="utf-8")
    assert "validate_parts" in bench
    assert "const PARTS: u32 = 128;" in bench
    assert bench.count("ModelInputMediaType::") >= 4
    cargo = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    assert 'name = "media_facts"' in cargo
    workflow = (ROOT / ".github/workflows/nightly-decide-budgets.yml").read_text(
        encoding="utf-8"
    )
    assert "--bench media_facts" in workflow


def test_memory_scaling_growth_above_2_2_fails() -> None:
    # spec: MEDULLA-DECISION-ENGINE-R154.2
    baseline = json.loads(
        (ROOT / "benches/baselines/decide.json").read_text(encoding="utf-8")
    )
    limit = baseline["scaling_limits"]["decide/memory_scaling"]
    assert limit["max_growth_per_doubling"] == 2.2

    # The same growth rule the check applies: (p95_large / p95_small)^(1 / log2(size
    # ratio)).
    def growth(small: float, large: float, ratio: float) -> float:
        return (large / small) ** (1.0 / math.log2(ratio))

    assert growth(1.0, 4.0, 4.0) <= limit["max_growth_per_doubling"]
    assert growth(1.0, 6.0, 4.0) > limit["max_growth_per_doubling"]
    # The bench writes the samples the check reads, and the check keys on them.
    bench = (ROOT / "benches/decide_budgets.rs").read_text(encoding="utf-8")
    assert '"decide/memory_scaling"' in bench and '"scaling": scaling' in bench
    xtask = (ROOT / "tools/xtask/src/decide_budgets.rs").read_text(encoding="utf-8")
    assert "scaling_limits" in xtask and "max_growth_per_doubling" in xtask
