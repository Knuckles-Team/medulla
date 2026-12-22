"""The tag workflow builds and checks; the release host publishes the same bytes."""

from pathlib import Path

import pytest
import yaml

pytestmark = pytest.mark.no_engine

ROOT = Path(__file__).resolve().parents[1]
RELEASE = ROOT / ".github" / "workflows" / "release.yml"
BUILDERS = {
    "build",
    "build-x86",
    "build-sdist",
    "release-fixed-point",
    "server-manifest",
}


def _jobs() -> dict:
    return yaml.safe_load(RELEASE.read_text(encoding="utf-8"))["jobs"]


@pytest.mark.spec("MEDULLA-CONTRACT-R070.13")
def test_the_tag_workflow_uploads_nothing_and_freezes_one_candidate_set() -> None:
    text = RELEASE.read_text(encoding="utf-8")
    for forbidden in ("PYPI_API_TOKEN", "twine", "publish-distribution", "pypi-token"):
        assert forbidden not in text, forbidden
    jobs = _jobs()
    for removed in ("publish-x86", "publish-sdist", "verify-pypi", "publish-pypi"):
        assert removed not in jobs, removed
    assert not (ROOT / ".github/actions/publish-distribution").exists()

    frozen = jobs["candidate-set"]
    assert set(frozen["needs"]) == BUILDERS
    assert frozen["permissions"] == {"contents": "read"}
    assert "refs/tags/v" in frozen["if"]
    steps = frozen["steps"]
    names = [step.get("name", "") for step in steps]
    upload = next(
        i
        for i, step in enumerate(steps)
        if step.get("with", {}).get("name") == "candidate-set"
    )
    for gate in (
        "Refuse a release wheel set without every required platform",
        "Require a complete Linux x86_64 wheel",
        "Require the tag to match the package version",
        "Freeze exact staged publication identity",
    ):
        assert names.index(gate) < upload, gate
    freeze = "\n".join(step.get("run", "") for step in steps)
    assert "publication.py preflight" in freeze and "sha256sum" in freeze
    # The digests of the images are frozen with the files.
    assert "sha256sum -- *.whl *.tar.gz publication.json candidate.json" in freeze
    uploaded = steps[upload]["with"]["path"]
    for member in (
        "dist/*.whl",
        "dist/*.tar.gz",
        "dist/publication.json",
        "dist/candidate.json",
        "dist/SHA256SUMS",
    ):
        assert member in uploaded, member
    assert steps[upload]["with"]["if-no-files-found"] == "error"
    assert jobs["github-release"]["needs"][0] == "candidate-set"


@pytest.mark.spec("MEDULLA-CONTRACT-R070.13")
def test_a_failed_builder_leaves_no_candidate_set() -> None:
    frozen = _jobs()["candidate-set"]
    # `always()` runs the job after a failed need, and the explicit success
    # condition on the fixed point keeps a partial build from producing a set;
    # the set gates then refuse any missing platform before the upload.
    assert "needs.release-fixed-point.result == 'success'" in frozen["if"]
    gates = [s.get("run", "") for s in frozen["steps"]]
    assert any("xtask verify-release-wheels" in run for run in gates)


@pytest.mark.spec("MEDULLA-CONTRACT-R070.12")
def test_the_recovery_workflow_uploads_nothing_and_has_no_quota_path() -> None:
    workflow = ROOT / ".github" / "workflows" / "release-publication-recovery.yml"
    text = workflow.read_text(encoding="utf-8")
    for forbidden in (
        "twine",
        "TWINE_",
        "PYPI_API_TOKEN",
        "inputs.publish",
        "quota",
        "postverify",
        "publication.py missing",
    ):
        assert forbidden not in text, forbidden
    document = yaml.safe_load(text)
    assert not (document[True]["workflow_dispatch"] or {}).get("inputs")
    script = (ROOT / "scripts" / "release_publication_recovery.py").read_text(
        encoding="utf-8"
    )
    assert "quota" not in script
    # no workflow in the tree holds the index token: the cluster release Job is
    # the one publisher
    for other in (ROOT / ".github" / "workflows").glob("*.yml"):
        assert "PYPI_API_TOKEN" not in other.read_text(encoding="utf-8"), other.name
