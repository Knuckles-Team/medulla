"""MEDULLA-CONTRACT-R073.1: workspace crates compile at opt-level 0, dependencies at 1.

The workspace crates are the code a developer changes, so dev and test build them with
the cheapest code generation; third-party dependencies keep `opt-level = 1`, which keeps
their cached artifacts valid. A per-crate test override is allowed only with a comment
naming the measured test runtime.
"""

from __future__ import annotations

import re
from pathlib import Path

import pytest
import tomllib

pytestmark = pytest.mark.no_engine

ROOT = Path(__file__).resolve().parents[1]


# spec: MEDULLA-CONTRACT-R073, MEDULLA-CONTRACT-R073.1
def test_workspace_crates_opt0_dependencies_opt1() -> None:
    text = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    profiles = tomllib.loads(text)["profile"]
    for name in ("dev", "test"):
        assert profiles[name]["opt-level"] == 0
        assert profiles[name]["package"]["*"] == {"opt-level": 1}
        overrides = [k for k in profiles[name]["package"] if k != "*"]
        for crate in overrides:
            header = f"[profile.{name}.package.{crate}]"
            at = text.index(header)
            comment = text[:at].rstrip().splitlines()[-1]
            assert comment.startswith("#") and re.search(
                r"\d+(\.\d+)?\s*(s|ms|min)", comment
            ), f"{header} needs a comment naming the measured test runtime"
