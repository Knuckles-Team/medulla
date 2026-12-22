"""MEDULLA-CONTRACT-R070.1, R070.3 and R070.4: every release ships a complete set."""

from __future__ import annotations

import importlib.util
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

import pytest
import yaml

pytestmark = pytest.mark.no_engine

ROOT = Path(__file__).resolve().parents[1]
WORKFLOW = yaml.safe_load((ROOT / ".github/workflows/release.yml").read_text())
LINUX_X86 = "medulla-3.3.6-py3-none-manylinux_2_28_x86_64.whl"
LINUX_ARM = "medulla-3.3.6-py3-none-manylinux_2_28_aarch64.whl"
WINDOWS = "medulla-3.3.6-py3-none-win_amd64.whl"
MACOS = "medulla-3.3.6-py3-none-macosx_11_0_arm64.whl"


def _recovery():
    path = ROOT / "scripts/release_publication_recovery.py"
    spec = importlib.util.spec_from_file_location("release_publication_recovery", path)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


@pytest.mark.spec("MEDULLA-CONTRACT-R070.1")
def test_the_release_gate_refuses_a_publish_without_a_windows_wheel() -> None:
    recovery = _recovery()
    with pytest.raises(ValueError, match="RELEASE_WHEEL_SET_INCOMPLETE") as refused:
        recovery.check_wheel_set([LINUX_X86, LINUX_ARM, MACOS])
    assert "windows-x86_64" in str(refused.value)
    assert "linux" not in str(refused.value).split("no wheel for ", 1)[1].split(";")[0]
    recovery.check_wheel_set([LINUX_X86, LINUX_ARM, WINDOWS])
    with pytest.raises(ValueError, match="macos-aarch64"):
        recovery.check_wheel_set([LINUX_X86, LINUX_ARM, WINDOWS], require_macos=True)

    # The workflow's candidate-set job names the same gate before anything is
    # handed to the release host; the workflow itself uploads nothing (R070.13).
    steps = WORKFLOW["jobs"]["candidate-set"]["steps"]
    assert any("xtask verify-release-wheels" in step.get("run", "") for step in steps)
    gate = next(
        step["run"]
        for step in steps
        if "xtask verify-release-wheels" in step.get("run", "")
    )
    assert "verify-release-wheels dist" in gate
    named = next(
        step["run"]
        for step in steps
        if step.get("name") == "Require the wheel of every platform"
    )
    for tag in ("manylinux_2_28_x86_64", "manylinux_2_28_aarch64", "win_amd64"):
        assert tag in named, tag
    # macOS comes from the announced file name until 3.3.7 (MEDULLA-CONTRACT-R070.15).
    assert any(
        step.get("run") == "python3 scripts/check_release_artifact_set.py dist"
        for step in steps
    )
    assert (
        "RELEASE_WHEEL_SET_INCOMPLETE"
        in (ROOT / "tools/xtask/src/verify_release_wheels.rs").read_text()
    )

    # The Windows server job is bounded below the six hour runner cap.
    server = WORKFLOW["jobs"]["server-binary"]
    assert server["timeout-minutes"] == "${{ matrix.timeout || 360 }}"
    windows = next(
        leg
        for leg in server["strategy"]["matrix"]["include"]
        if leg["name"] == "windows-x86_64"
    )
    assert windows["timeout"] == 300 and not windows.get("optional")


@pytest.mark.spec("MEDULLA-CONTRACT-R070.4")
def test_every_platform_is_required_and_nothing_leaves_an_incomplete_run() -> None:
    jobs = WORKFLOW["jobs"]
    platforms = {"": "windows-x86_64", "-linux": "linux-aarch64"}
    for name, platform in (
        (f"{job}{suffix}", platform)
        for job in ("server-binary", "build")
        for suffix, platform in platforms.items()
    ):
        job = jobs[name]
        assert "continue-on-error" not in job, name
        legs = job["strategy"]["matrix"]["include"]
        assert [leg["name"] for leg in legs] == [platform]
        assert not any("optional" in leg for leg in legs), name
        # Each platform is a job of its own, so a failed one leaves the others alone.
        for step in job["steps"]:
            retention = step.get("with", {}).get("retention-days")
            assert retention is None, (name, step.get("name"))

    def reaches(name: str) -> bool:
        needs = jobs[name].get("needs", [])
        needs = [needs] if isinstance(needs, str) else needs
        return "verify-release-set" in needs or any(map(reaches, needs))

    # No image goes to a registry: only the frozen sets and the draft need every file.
    for name in ("candidate-set", "follow-set", "github-release"):
        assert reaches(name), name
    # Each of these jobs names the results it stands on. A failed one skips it.
    for name, results in {
        "server-image": ["build-linux"],
        "server-manifest": ["server-image", "release-fixed-point"],
        "candidate-set": ["verify-release-set", "server-manifest"],
        "follow-set": ["candidate-set", "build-macos", "build-sdist"],
        "github-release": ["candidate-set", "method-codec", "symbols-gate"],
    }.items():
        for needed in results:
            condition = f"needs.{needed}.result == 'success'"
            assert condition in jobs[name]["if"], (name, needed)
            assert needed in jobs[name]["needs"], (name, needed)
        assert "always()" not in jobs[name]["if"], name


@pytest.mark.spec("MEDULLA-CONTRACT-R070.3")
def test_the_wheel_smoke_step_asserts_the_version_and_the_windows_server_binary() -> (
    None
):
    smoke = next(
        step
        for step in WORKFLOW["jobs"]["build"]["steps"]
        if step.get("name", "").startswith("Smoke test")
    )
    assert smoke["run"] == "bash scripts/release_wheel_smoke.sh"
    assert "RELEASE_VERSION" in smoke["env"]
    script = (ROOT / "scripts/release_wheel_smoke.sh").read_text()
    assert "medulla.medulla_version()" in script
    assert "EXPECTED_VERSION" in script
    assert "medulla/_bin/medulla-server.exe" in script
    assert "*-windows-*" in script


def _artifact_set(directory: Path) -> subprocess.CompletedProcess[bytes]:
    """The real gate in a tree of its own, where no file is announced for later."""
    root = directory.parent / "root"
    (root / "scripts").mkdir(parents=True, exist_ok=True)
    for name in (
        "check_release_artifact_set.py",
        "release_candidate_set.py",
        "release_publication_recovery.py",
    ):
        shutil.copy(ROOT / "scripts" / name, root / "scripts" / name)
    return subprocess.run(
        [
            sys.executable,
            str(root / "scripts/check_release_artifact_set.py"),
            str(directory),
        ],
        capture_output=True,
    )


@pytest.mark.spec("MEDULLA-CONTRACT-R070.4")
def test_the_release_set_guard_fails_when_a_platform_wheel_or_the_sdist_is_absent() -> (
    None
):
    # The guard runs after the wheel matrix whatever the legs concluded: a
    # failed leg skips every downstream check but cannot skip this one, and it
    # runs on tags and dispatches alike (3.3.4/3.3.5 shipped partial sets).
    guard = WORKFLOW["jobs"]["verify-release-set"]
    assert guard["needs"] == [
        "guard",
        "build",
        "build-linux",
        "build-x86",
        "build-sdist",
    ]
    assert guard["if"].startswith("!cancelled()")
    assert "workflow_dispatch" in guard["if"]
    staged = [
        step
        for step in guard["steps"]
        if step.get("uses", "").startswith("actions/download-artifact@")
    ]
    assert len(staged) == 2
    assert all(step.get("continue-on-error") is True for step in staged)
    gate = next(
        step
        for step in guard["steps"]
        if "check_release_artifact_set.py" in step.get("run", "")
    )
    assert gate["run"] == "python scripts/check_release_artifact_set.py dist"

    # The workflow publishes nothing: the sdist is built, set-checked and frozen
    # into the candidate set beside the wheels (R070.13).
    assert "publish-sdist" not in WORKFLOW["jobs"]
    assert set(WORKFLOW["jobs"]["candidate-set"]["needs"]) == {
        "build",
        "build-linux",
        "build-x86",
        "build-sdist",
        "verify-release-set",
        "release-fixed-point",
        "server-manifest",
    }
    assert not any(
        "publish-distribution" in str(step.get("uses", ""))
        for step in WORKFLOW["jobs"]["candidate-set"]["steps"]
    )

    # The gate's own behaviour, run on the real script: known-bad inputs fail
    # and name the gap; an empty universe fails; the complete set passes.
    with tempfile.TemporaryDirectory() as directory:
        dist = Path(directory) / "dist"
        dist.mkdir()
        for name in (LINUX_X86, LINUX_ARM, WINDOWS, MACOS):
            (dist / name).write_bytes(b"wheel")
        (dist / "medulla-3.3.6.tar.gz").write_bytes(b"sdist")
        complete = _artifact_set(dist)
        assert complete.returncode == 0, complete.stderr.decode()
        assert "release artifact set complete" in complete.stdout.decode()
        assert "checked 5 artifact(s)" in complete.stdout.decode()

        (dist / WINDOWS).unlink()
        refused = _artifact_set(dist)
        assert refused.returncode != 0
        error = refused.stderr.decode()
        assert "RELEASE_WHEEL_SET_INCOMPLETE" in error
        assert "windows-x86_64" in error

        (dist / WINDOWS).write_bytes(b"wheel")
        (dist / "medulla-3.3.6.tar.gz").unlink()
        no_sdist = _artifact_set(dist)
        assert no_sdist.returncode != 0
        assert "no source archive" in no_sdist.stderr.decode()

        empty = Path(directory) / "empty"
        empty.mkdir()
        blank = _artifact_set(empty)
        assert blank.returncode != 0
        assert "RELEASE_ARTIFACT_SET_EMPTY" in blank.stderr.decode()

        gone = _artifact_set(Path(directory) / "absent")
        assert gone.returncode != 0
        assert "RELEASE_ARTIFACT_SET_EMPTY" in gone.stderr.decode()
