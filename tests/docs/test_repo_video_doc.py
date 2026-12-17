"""The onboarding video source states what the repository documents (MEDULLA-VIDEO).

Static contract test: it reads the committed JSON sources and the documents they
echo, never the engine. Every sentence names the document it echoes, so the
video cannot drift away from the repository's own words.
"""

# spec: MEDULLA-VIDEO-R001.1
# spec: MEDULLA-VIDEO-R001.2
# spec: MEDULLA-VIDEO-R001.3
# spec: MEDULLA-VIDEO-R001.4

import ast
import hashlib
import json
import re
from pathlib import Path

import pytest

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
SCENE_KINDS = {
    "title",
    "diagram",
    "code",
    "stat",
    "chain",
    "terminal",
    "quote",
    "endcard",
    "canopy",
}
MIN_DISTINCT_KINDS = 6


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


def test_every_sentence_declares_its_scene() -> None:
    """MEDULLA-VIDEO-R001.3: one scene per sentence, kind and ref, grounded."""
    kinds: set[str] = set()
    for index, sentence in enumerate(_sentences()):
        scene = sentence.get("scene")
        assert isinstance(scene, dict), f"sentence {index} declares no scene"
        kind = scene.get("kind")
        assert kind in SCENE_KINDS, f"sentence {index} declares scene kind {kind!r}"
        ref = scene.get("ref")
        assert isinstance(ref, str) and ref.strip(), (
            f"sentence {index} scene {kind} holds no ref"
        )
        kinds.add(kind)
        if kind == "diagram":
            assert (ROOT / ref).is_file(), ref
        elif kind == "code":
            path, _, span = ref.partition("#")
            target = ROOT / path
            assert target.is_file(), path
            low, _, high = span.removeprefix("L").partition("-L")
            total = len(target.read_text(encoding="utf-8").splitlines())
            assert 1 <= int(low) <= int(high) <= total, ref
        elif kind == "terminal" and "pip install" in sentence["text"]:
            assert ref.startswith("pip install "), ref
        elif kind == "canopy":
            assert ref == "canopy:medulla", ref
        elif kind == "chain":
            assert ref.startswith("catalogue:UC-"), ref
        elif kind == "stat":
            assert ref == "specs" and (ROOT / "specs").is_dir(), ref
        elif kind == "title":
            assert ref == "repo", ref
        elif kind == "quote":
            assert ref == "sentence", ref
        elif kind == "endcard":
            assert ref == "links", ref
    assert len(kinds) >= MIN_DISTINCT_KINDS, (
        f"the script paints only {len(kinds)} kinds; a video needs variety"
    )


def test_the_code_scenes_name_a_documented_symbol() -> None:
    """MEDULLA-VIDEO-R001.4: the code span holds a public item the sentence names."""
    item_rules = {
        ".rs": re.compile(r"^\s*pub (?:async )?(?:fn|struct|enum) (\w+)"),
        ".py": re.compile(r"^\s*(?:async )?(?:def|class) (\w+)"),
    }
    for index, sentence in enumerate(_sentences()):
        scene = sentence["scene"]
        if scene["kind"] != "code":
            continue
        path, _, span = scene["ref"].partition("#")
        target = ROOT / path
        rule = item_rules.get(target.suffix)
        if rule is None:
            # A markdown span names its lines, not a public symbol.
            continue
        low, _, high = span.removeprefix("L").partition("-L")
        region = target.read_text(encoding="utf-8").splitlines()[
            int(low) - 1 : int(high)
        ]
        names = {
            match.group(1) for line in region for match in [rule.match(line)] if match
        }
        assert names, f"sentence {index} span holds no public item: {scene['ref']}"
        spoken = set(re.findall(r"[a-z0-9]+", sentence["text"].lower()))
        named = any(
            any(
                part in spoken or any(word.startswith(part) for word in spoken)
                for word in spoken
            )
            for name in names
            for part in name.split("_")
        )
        assert named, f"sentence {index} names no item in {scene['ref']}: {names}"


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
    assert "docs/video/digest.json" in surfaces


def test_the_scene_content_digest_matches_the_sources() -> None:
    record = json.loads((ROOT / "docs/video/digest.json").read_text(encoding="utf-8"))
    digest = hashlib.sha256()
    for name in ("script.json", "scene.json"):
        data = json.loads((ROOT / "docs/video" / name).read_text(encoding="utf-8"))
        digest.update(
            json.dumps(data, sort_keys=True, separators=(",", ":")).encode("utf-8")
        )
    assert record["digest"] == digest.hexdigest()


def test_the_readme_links_the_video_by_release_asset_url() -> None:
    text = README.read_text(encoding="utf-8")
    assert "github.com/Knuckles-Team/medulla/releases/download/video-" in text
    assert "final.mp4" in text
    assert "poster.png" in text
    # The Pages deploy carries zero video bytes: no video render input.
    assert "repo_video_enabled" not in PAGES.read_text(encoding="utf-8")
