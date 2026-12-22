"""The onboarding video source states what the repository documents (MEDULLA-VIDEO).

Static contract test: it reads the committed JSON sources and the documents they
echo, never the engine. Every sentence names the document it echoes, so the
video cannot drift away from the repository's own words.
"""

# spec: MEDULLA-VIDEO-R001.1
# spec: MEDULLA-VIDEO-R001.2

import ast
import json
import re
from pathlib import Path

import pytest
import yaml

pytestmark = pytest.mark.no_engine

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "docs/video/script.json"
SCENE = ROOT / "docs/video/scene.json"
PAGES = ROOT / ".github/workflows/pages.yml"
README = ROOT / "README.md"
PRIVACY = ROOT / "tests/test_documentation_privacy.py"
MAX_SENTENCES = 40
MAX_WORDS = 32
SPEED_RANGE = (80, 260)


def _script() -> dict:
    return json.loads(SCRIPT.read_text(encoding="utf-8"))


def _sentences() -> list[dict]:
    return _script()["sentences"]


def test_the_video_source_shape_is_valid() -> None:
    data = _script()
    assert isinstance(data["voice"], str) and data["voice"]
    assert SPEED_RANGE[0] <= data["speed"] <= SPEED_RANGE[1]
    assert 1 <= len(data["sentences"]) <= MAX_SENTENCES
    for index, sentence in enumerate(data["sentences"]):
        assert isinstance(sentence, dict), index
        text = sentence.get("text")
        assert isinstance(text, str) and text.strip(), index
        assert isinstance(sentence.get("source"), str), index
        if sentence.get("beat") is not None:
            assert isinstance(sentence["beat"], str), index
    scene = json.loads(SCENE.read_text(encoding="utf-8"))
    assert isinstance(scene["title"], str) and scene["title"].strip()
    for slot in ("bg1", "bg2", "accent", "subject", "text"):
        assert re.fullmatch(r"#[0-9a-fA-F]{6}", scene["palette"][slot]), slot


def test_the_video_source_stays_inside_the_sentence_ceiling() -> None:
    assert len(_sentences()) <= MAX_SENTENCES
    for sentence in _sentences():
        assert len(sentence["text"].split()) <= MAX_WORDS


def test_the_video_source_names_its_grounding() -> None:
    for sentence in _sentences():
        source = ROOT / sentence["source"]
        assert source.is_file(), sentence["source"]
        if "pip install" in sentence["text"]:
            command = sentence["text"].split("pip install ")[1].split(",")[0]
            assert f"pip install {command}" in source.read_text(encoding="utf-8")


def _public_surfaces() -> tuple[str, ...]:
    tree = ast.parse(PRIVACY.read_text(encoding="utf-8"))
    for node in ast.walk(tree):
        if isinstance(node, ast.Assign) and any(
            isinstance(target, ast.Name) and target.id == "PUBLIC_SURFACES"
            for target in node.targets
        ):
            if not isinstance(node.value, ast.Tuple):
                raise AssertionError("PUBLIC_SURFACES is not a tuple literal")
            surfaces: list[str] = []
            for element in node.value.elts:
                if not isinstance(element, ast.Constant):
                    raise AssertionError("PUBLIC_SURFACES entries must be constants")
                if not isinstance(element.value, str):
                    raise AssertionError("PUBLIC_SURFACES entries must be strings")
                surfaces.append(element.value)
            return tuple(surfaces)
    raise AssertionError("PUBLIC_SURFACES not found")


def test_the_video_source_is_a_privacy_surface() -> None:
    surfaces = _public_surfaces()
    assert "docs/video/script.json" in surfaces
    assert "docs/video/scene.json" in surfaces


def test_the_pages_deploy_carries_no_video_input() -> None:
    workflow = yaml.safe_load(PAGES.read_text(encoding="utf-8"))
    calls = [
        job
        for job in workflow["jobs"].values()
        if str(job.get("uses", "")).endswith("pages_pipeline.yml@main")
    ]
    assert calls, "no job calls pages_pipeline.yml@main"
    for job in calls:
        assert "repo_video_enabled" not in job["with"]


def _served_addresses() -> set[str]:
    """The site root, the two Canopy views and one redirect for each page."""
    served = {"", "spec-delivery/", "architecture/"}
    for page in (ROOT / "docs").rglob("*.md"):
        path = page.relative_to(ROOT / "docs").with_suffix("")
        parts = path.parts[:-1] if path.name == "index" else path.parts
        served.add("".join(f"{part}/" for part in parts))
    return served


def test_the_readme_links_no_video_and_only_served_addresses() -> None:
    text = README.read_text(encoding="utf-8")
    assert not re.search(r"\.(mp4|webm|mov)\b", text)
    site = r"https://knuckles-team\.github\.io/medulla/"
    linked = re.findall(site + r"([^\s\"')#>]*)", text)
    assert linked, "the README links no page of the site"
    served = _served_addresses()
    dead = [address for address in linked if address not in served]
    assert dead == []
