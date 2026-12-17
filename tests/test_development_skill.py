"""The development skill ships its references and says when not to load it (R032)."""

from __future__ import annotations

import re
from pathlib import Path

import pytest

SKILL = (
    Path(__file__).resolve().parents[1] / "medulla" / "skills" / "medulla-development"
)


@pytest.mark.spec("MEDULLA-SDLC-R032")
def test_skill_names_every_reference_it_ships_and_says_when_not_to_load() -> None:
    text = (SKILL / "SKILL.md").read_text(encoding="utf-8")
    shipped = {p.name for p in (SKILL / "references").glob("*.md")}
    assert "guardrails.md" in shipped
    named = set(re.findall(r"references/([a-z-]+\.md)", text))
    assert {"guardrails.md"} <= named
    assert named <= shipped, sorted(named - shipped)
    assert shipped <= named, sorted(shipped - named)
    description = text.split("---", 2)[1].lower()
    assert "not for using the engine" in description
