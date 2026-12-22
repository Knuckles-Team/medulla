"""Version-tag documentation must deploy without waiting for the release queue."""

import re
from pathlib import Path
from typing import Any

import pytest
import yaml

pytestmark = pytest.mark.no_engine

WORKFLOWS = Path(__file__).resolve().parents[1] / ".github" / "workflows"


def _workflow(name: str) -> dict[str, Any]:
    return yaml.safe_load((WORKFLOWS / name).read_text(encoding="utf-8"))


def test_pages_deploys_on_version_tags_independently_of_release() -> None:
    pages = _workflow("pages.yml")
    release = _workflow("release.yml")
    # BaseLoader keeps GitHub's `on` key rather than YAML 1.1's boolean True.
    triggers = yaml.load(
        (WORKFLOWS / "pages.yml").read_text(encoding="utf-8"), Loader=yaml.BaseLoader
    )["on"]
    assert triggers == {"push": {"tags": ["v*", "!v*-rc.*"]}, "workflow_dispatch": ""}
    assert pages["concurrency"] == {
        "group": "pages-${{ github.ref }}",
        "cancel-in-progress": False,
    }
    assert pages["concurrency"]["group"] != release["concurrency"]["group"]
    assert set(pages["jobs"]) == {"pages"}
    assert "pages" not in release["jobs"]
    assert "needs" not in pages["jobs"]["pages"]


def test_pages_preserves_tag_only_native_dashboard_deployment() -> None:
    workflow = _workflow("pages.yml")
    assert workflow["permissions"] == {"contents": "read"}
    # Retain the shared native Pages implementation and its existing access.
    # The explicit guard also protects against future trigger additions: only
    # version tags and manual dispatch reach the github-pages environment.
    assert workflow["jobs"]["pages"] == {
        "name": "Deploy GitHub Pages",
        "if": (
            "github.event_name == 'workflow_dispatch' || "
            "startsWith(github.ref, 'refs/tags/v')"
        ),
        "uses": "Knuckles-Team/pipelines/.github/workflows/pages_pipeline.yml@main",
        "with": {
            "content_source": "docs",
        },
        "permissions": {
            "contents": "write",
            "pages": "write",
            "id-token": "write",
        },
    }


def test_documentation_build_stands_alone() -> None:
    root = WORKFLOWS.parents[1]
    mkdocs = (root / "mkdocs.yml").read_text(encoding="utf-8")
    # The build reads nothing that is checked out from another repository.
    assert "\ntheme:\n  name: material\n" in mkdocs
    assert "INHERIT:" not in mkdocs
    assert ".pipeline-theme" not in mkdocs
    pages = re.findall(r": (\S+\.md)$", mkdocs, re.MULTILINE)
    assert "index.md" in pages
    missing = [p for p in pages if "://" not in p and not (root / "docs" / p).is_file()]
    assert missing == []
    # The front site renders the pages and loads no project stylesheet.
    assert not list((root / "docs").rglob("*.css"))
