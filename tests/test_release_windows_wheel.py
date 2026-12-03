"""MEDULLA-CONTRACT-R070.1 and R070.3: every release ships a Windows wheel."""

from __future__ import annotations

import importlib.util
import sys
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

    # The workflow publish path names the same gate, before the source archive.
    steps = WORKFLOW["jobs"]["verify-pypi"]["steps"]
    names = [step.get("name", "") for step in steps]
    gate = next(
        i
        for i, step in enumerate(steps)
        if "xtask verify-release-wheels" in step.get("run", "")
    )
    assert gate < names.index("Publish the source distribution to PyPI")
    # The gate and the xtask module agree: macOS stays optional while its leg is.
    macos = next(
        leg
        for leg in WORKFLOW["jobs"]["build"]["strategy"]["matrix"]["include"]
        if leg["name"] == "macos-aarch64"
    )
    assert macos["optional"] is True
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
