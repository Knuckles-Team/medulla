"""ARM64 linker selection contracts without native compilation or network."""

import os
import subprocess
from pathlib import Path

import pytest
import tomllib
import yaml

ROOT = Path(__file__).resolve().parents[1]
HELPER = ROOT / "scripts/configure_arm64_linker.sh"
# MEDULLA-CONTRACT-R078.1: the fixture rustc reports the tracked pin, derived
# from rust-toolchain.toml, so the preflight's reviewed literal cannot drift.
TRACKED_CHANNEL = tomllib.loads((ROOT / "rust-toolchain.toml").read_text())[
    "toolchain"
]["channel"]


def fixture_tools(
    tmp_path: Path,
    *,
    # MEDULLA-CONTRACT-R078.1: mirrors the reviewed LLD literal in the
    # preflight script; the probe workflow re-reviews it against the
    # bundled toolchain on every run.
    version: str = "LLD 23.1.5",
) -> Path:
    tools = tmp_path / "bin"
    tools.mkdir()
    shim = tmp_path / "lib/rustlib/aarch64-unknown-linux-gnu/bin/gcc-ld"
    shim.mkdir(parents=True)
    scripts = {
        tools / "uname": "echo aarch64",
        tools / "rustc": (
            f'case "$*" in "--print sysroot") echo "{tmp_path}";;'
            f' *) echo "rustc {TRACKED_CHANNEL}";; esac'
        ),
        tools / "cc": f'echo "{version}"',
        tools / "ld": "echo 'GNU ld fixture'",
        shim / "ld.lld": f'echo "{version}"',
    }
    for path, text in scripts.items():
        path.write_text("#!/bin/sh\n" + text + "\n")
        path.chmod(0o755)
    return tools


def invoke(tools: Path, flags: str, target: str = "aarch64-unknown-linux-gnu"):
    return subprocess.run(
        [
            "bash",
            "-euc",
            'source "$1" "$2"; printf "FLAGS=%s\\n" "$CARGO_ENCODED_RUSTFLAGS"',
            "probe",
            str(HELPER),
            target,
        ],
        env={
            **os.environ,
            "PATH": f"{tools}:{os.environ['PATH']}",
            "CARGO_ENCODED_RUSTFLAGS": flags,
        },
        text=True,
        capture_output=True,
        check=False,
    )


def _step_by_id(steps, step_id):
    """The one composite step carrying this id.

    A step's POSITION is not stable across a change to its action: both actions
    these contracts read gained an earlier step (the dependency-closure step of
    MEDULLA-CONTRACT-R069.5 in ``folded-wheel`` and the registry-mount step of
    MEDULLA-CONTRACT-R053.14.1 in ``release-maturin``). A contract therefore
    selects the step it names instead of indexing the first one, so an added
    step neither hides the step under test nor moves it.
    """
    matches = [step for step in steps if step.get("id") == step_id]
    assert len(matches) == 1, (step_id, len(matches))
    return matches[0]


def _step_using(steps, prefix):
    """The one composite step whose ``uses`` starts with this prefix."""
    matches = [step for step in steps if str(step.get("uses", "")).startswith(prefix)]
    assert len(matches) == 1, (prefix, len(matches))
    return matches[0]


@pytest.mark.spec("MEDULLA-CONTRACT-R078.1")
def test_preserves_encoded_flags_and_selects_container_shim(tmp_path):
    tools = fixture_tools(tmp_path)
    original = "--remap-path-prefix=/source with spaces=/build/source\x1f-Cdebuginfo=0"
    result = invoke(tools, original)
    assert result.returncode == 0, result.stderr
    suffix = (
        f"\x1f-Clink-arg=-B{tmp_path}/lib/rustlib/"
        "aarch64-unknown-linux-gnu/bin/gcc-ld\x1f-Clink-arg=-fuse-ld=lld"
    )
    assert f"FLAGS={original}{suffix}\n" in result.stdout


@pytest.mark.parametrize(
    "target",
    ["x86_64-unknown-linux-gnu", "aarch64-apple-darwin", "x86_64-pc-windows-msvc"],
)
def test_other_targets_keep_flags_unchanged(tmp_path, target):
    result = invoke(tmp_path, "keep-this", target)
    assert result.returncode == 0
    assert result.stdout == "FLAGS=keep-this\n"


@pytest.mark.parametrize(
    "failure", ["missing", "version", "driver", "remaps", "host", "rust"]
)
def test_fails_closed(tmp_path, failure):
    tools = fixture_tools(tmp_path)
    flags = "--remap-path-prefix=/a=/b"
    if failure == "missing":
        (tmp_path / "lib/rustlib/aarch64-unknown-linux-gnu/bin/gcc-ld/ld.lld").unlink()
    elif failure == "version":
        (
            tmp_path / "lib/rustlib/aarch64-unknown-linux-gnu/bin/gcc-ld/ld.lld"
        ).write_text("#!/bin/sh\necho 'LLD 99.0.0'\n")
    elif failure == "driver":
        (tools / "cc").write_text("#!/bin/sh\necho 'GNU ld fixture'\n")
    elif failure == "remaps":
        flags = ""
    elif failure == "host":
        (tools / "uname").write_text("#!/bin/sh\necho x86_64\n")
    elif failure == "rust":
        (tools / "rustc").write_text("#!/bin/sh\necho 'rustc 1.98.0'\n")
    assert invoke(tools, flags).returncode != 0


def test_all_three_maturin_containers_select_linker_after_setup():
    action = yaml.safe_load(
        (ROOT / ".github/actions/folded-wheel/action.yml").read_text()
    )
    builds = [
        step
        for step in action["runs"]["steps"]
        if step.get("uses", "") == "./.github/actions/release-maturin"
    ]
    assert len(builds) == 2
    shared = _step_using(
        yaml.safe_load(
            (ROOT / ".github/actions/release-maturin/action.yml").read_text()
        )["runs"]["steps"],
        "PyO3/maturin-action@",
    )
    assert (
        shared["uses"] == "PyO3/maturin-action@e83996d129638aa358a18fbd1dfb82f0b0fb5d3b"
    )
    assert (
        shared["with"]["before-script-linux"].splitlines()[0]
        == "source scripts/configure_arm64_linker.sh '${{ env.MEDULLA_WHEEL_TARGET }}'"
    )


def test_probe_is_bounded_hosted_and_nonpublishing():
    workflow = yaml.safe_load(
        (ROOT / ".github/workflows/arm64-linker-probe.yml").read_text()
    )
    job = workflow["jobs"]["probe"]
    assert job["runs-on"] == "ubuntu-24.04-arm"
    assert job["timeout-minutes"] == 10
    assert workflow["permissions"] == {"contents": "read"}
    step = next(
        step
        for step in job["steps"]
        if step.get("uses", "") == "./.github/actions/release-maturin"
    )
    assert step["with"]["container"].endswith(
        "@sha256:acc4e63610fef1da3d687322793665205415c2b22c0d2e403f1a44eb834d63fc"
    )
    assert step["with"]["maturin-version"] == "1.15.0"
    assert step["with"]["prepare-script"] == "scripts/probe_arm64_linker.sh"
    assert job["env"]["MEDULLA_WHEEL_TARGET"] == "aarch64-unknown-linux-gnu"
    assert job["env"]["MEDULLA_WHEEL_MANYLINUX"] == "2_28"
    assert all("upload" not in step.get("uses", "") for step in job["steps"])


def test_pass_target_is_mounted_and_reproduction_starts_clean(tmp_path):
    action = yaml.safe_load(
        (ROOT / ".github/actions/folded-wheel/action.yml").read_text()
    )
    steps = action["runs"]["steps"]
    selector = _step_by_id(steps, "build-environment")["run"]
    target = tmp_path / "medulla-release-target"
    env_file = tmp_path / "github-env"
    env_file.touch()
    environment = {
        **os.environ,
        "RUNNER_TEMP": str(tmp_path),
        "GITHUB_ENV": str(env_file),
    }
    # Execute the actual selector twice: a primary artifact must not survive
    # the reproduction pass, while the directory/path stays consistent. The primary
    # pass keeps the target so the restored compile cache is not discarded.
    environment["MEDULLA_PASS"] = "primary"
    target.mkdir()
    (target / "restored-cache").write_text("kept")
    subprocess.run(["bash", "-eu", "-c", selector], env=environment, check=True)
    assert (target / "restored-cache").exists()
    environment["MEDULLA_PASS"] = "reproduction"
    for _ in range(2):
        target.mkdir(parents=True, exist_ok=True)
        marker = target / "previous-pass-artifact"
        marker.write_text("must not be reused")
        subprocess.run(["bash", "-eu", "-c", selector], env=environment, check=True)
        assert target.is_dir() and not marker.exists()
    assert env_file.read_text().splitlines() == [f"CARGO_TARGET_DIR={target}"] * 3
    builds = [
        step
        for step in steps
        if step.get("uses", "") == "./.github/actions/release-maturin"
    ]
    assert len(builds) == 2
    shared = _step_using(
        yaml.safe_load(
            (ROOT / ".github/actions/release-maturin/action.yml").read_text()
        )["runs"]["steps"],
        "PyO3/maturin-action@",
    )
    docker_options = shared["with"]["docker-options"]
    assert docker_options.startswith(
        '--volume "${{ env.CARGO_TARGET_DIR }}:${{ env.CARGO_TARGET_DIR }}"'
    )
    # MEDULLA-CONTRACT-R053.14.1: the registry cache mount is a build-input
    # cache (index + .crate files), never a credential or temporary directory.
    assert "${{ steps.registry-mount.outputs.args }}" in docker_options


@pytest.mark.parametrize(
    "target",
    ["aarch64-unknown-linux-gnu", "x86_64-unknown-linux-gnu", "aarch64-apple-darwin"],
)
def test_platform_overrides_preserve_exact_probed_environments(tmp_path, target):
    action = yaml.safe_load(
        (ROOT / ".github/actions/folded-wheel/action.yml").read_text()
    )
    steps = action["runs"]["steps"]
    selector = _step_by_id(steps, "build-environment")["run"]
    outputs = tmp_path / "outputs"
    outputs.touch()
    environment = {
        **os.environ,
        "RUNNER_TEMP": str(tmp_path),
        "GITHUB_ENV": str(tmp_path / "env"),
        "GITHUB_OUTPUT": str(outputs),
        "MEDULLA_WHEEL_TARGET": target,
        "MEDULLA_PASS": "primary",
    }
    subprocess.run(["bash", "-eu", "-c", selector], env=environment, check=True)
    if target == "aarch64-unknown-linux-gnu":
        assert outputs.read_text().splitlines() == [
            "container=quay.io/pypa/manylinux_2_28_aarch64@sha256:acc4e63610fef1da3d687322793665205415c2b22c0d2e403f1a44eb834d63fc",
            "maturin-version=1.15.0",
        ]
    elif target.endswith("-apple-darwin"):
        assert outputs.read_text().splitlines() == [
            "maturin-version=1.15.0",
        ]
    else:
        assert outputs.read_text() == ""
    for step in steps:
        if step.get("uses", "") == "./.github/actions/release-maturin":
            assert (
                step["with"]["container"]
                == "${{ steps.build-environment.outputs.container }}"
            )
            assert (
                step["with"]["maturin-version"]
                == "${{ steps.build-environment.outputs.maturin-version }}"
            )


def test_preparation_is_optional_and_cannot_replace_linker_preflight():
    action = yaml.safe_load(
        (ROOT / ".github/actions/release-maturin/action.yml").read_text()
    )
    assert action["inputs"]["prepare-script"]["default"] == ""
    step = _step_using(action["runs"]["steps"], "PyO3/maturin-action@")
    assert step["env"]["CARGO_EG_PREPARE_SCRIPT"] == "${{ inputs.prepare-script }}"
    hook = step["with"]["before-script-linux"]
    assert hook.index("configure_arm64_linker.sh") < hook.index(
        'source "$CARGO_EG_PREPARE_SCRIPT"'
    )
    release = yaml.safe_load(
        (ROOT / ".github/actions/folded-wheel/action.yml").read_text()
    )
    builds = [
        step
        for step in release["runs"]["steps"]
        if step.get("uses") == "./.github/actions/release-maturin"
    ]
    assert len(builds) == 2
    numeric = next(step for step in builds if "numdist" in step["with"]["args"])
    assert "prepare-script" not in numeric["with"]
    # The engine build compiles the server in-container only when no prebuilt
    # server artifact is supplied (single-job callers); release.yml's wheel jobs
    # fold the binary built once by the server-binary job.
    engine = next(step for step in builds if step is not numeric)
    assert engine["with"]["prepare-script"] == (
        "${{ inputs.server-artifact == '' && 'scripts/build_release_server.sh' || '' }}"
    )
