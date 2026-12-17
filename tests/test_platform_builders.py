"""MEDULLA-CONTRACT-R070.5 to R070.9: Windows release builds on a Linux builder.

These tests run the builder scripts' own refusals and record logic. They start no
compiler, no container and no virtual machine.
"""

from __future__ import annotations

import json
import os
import subprocess
from pathlib import Path

import pytest

pytestmark = pytest.mark.no_engine

ROOT = Path(__file__).resolve().parents[1]
BUILDERS = ROOT / "scripts" / "platform_builders"
PINS = ROOT / "docker" / "platform-builders" / "windows-cross" / "pins.env"
DIGEST = "sha256:" + "a" * 64


def _run(script: str, *args: str, env: dict[str, str] | None = None):
    return subprocess.run(
        ["bash", str(BUILDERS / script), *args],
        capture_output=True,
        text=True,
        env={**os.environ, **(env or {})},
        check=False,
    )


def _load(name: str):
    import importlib.util
    import sys

    path = BUILDERS / f"{name}.py"
    spec = importlib.util.spec_from_file_location(name, path)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


@pytest.mark.spec("MEDULLA-CONTRACT-R070.5")
def test_the_image_build_refuses_a_base_image_that_is_not_pinned_by_digest() -> None:
    refused = _run("windows_cross_image.sh", "--base", "debian:stable", "--tag", "x")
    assert refused.returncode == 1
    assert "BASE_IMAGE_NOT_PINNED" in refused.stderr


@pytest.mark.spec("MEDULLA-CONTRACT-R070.5")
def test_the_image_build_passes_every_pin_and_the_checkout_toolchain() -> None:
    built = _run(
        "windows_cross_image.sh",
        "--base",
        f"registry.invalid/base@{DIGEST}",
        "--tag",
        "x",
        env={"CONTAINER_RUNTIME": "echo"},
    )
    assert built.returncode == 0, built.stderr
    pins = dict(
        line.split("=", 1)
        for line in PINS.read_text().splitlines()
        if line and not line.startswith("#")
    )
    for name in ("RUSTUP_INIT_SHA256", "CARGO_XWIN_SHA256", "MATURIN_WHEEL_SHA256"):
        assert f"{name}={pins[name]}" in built.stdout
    channel = (ROOT / "rust-toolchain.toml").read_text()
    assert f'channel = "{pins["RUST_TOOLCHAIN"]}"' in channel


@pytest.mark.spec("MEDULLA-CONTRACT-R070.5")
def test_the_sysroot_script_refuses_without_the_licence_acceptance_and_without_pins(
    tmp_path: Path,
) -> None:
    refused = _run("windows_cross_sysroot.sh", "--image", "x", "--out", str(tmp_path))
    assert refused.returncode == 1 and "LICENCE_NOT_ACCEPTED" in refused.stderr
    unpinned = _run(
        "windows_cross_sysroot.sh",
        "--image",
        "x",
        "--out",
        str(tmp_path),
        "--accept-microsoft-licence",
        env={"CONTAINER_RUNTIME": "echo"},
    )
    assert unpinned.returncode == 1 and "SYSROOT_VERSIONS_UNPINNED" in unpinned.stderr


@pytest.mark.spec("MEDULLA-CONTRACT-R070.5")
def test_the_build_refuses_a_sysroot_whose_digest_differs_from_the_job(
    tmp_path: Path,
) -> None:
    repo = tmp_path / "repo"
    repo.mkdir()
    env = {
        "GIT_AUTHOR_NAME": "t",
        "GIT_AUTHOR_EMAIL": "t@example.invalid",
        "GIT_COMMITTER_NAME": "t",
        "GIT_COMMITTER_EMAIL": "t@example.invalid",
    }
    subprocess.run(["git", "init", "-q", str(repo)], check=True)
    (repo / "f").write_text("x")
    subprocess.run(["git", "-C", str(repo), "add", "f"], check=True)
    subprocess.run(
        ["git", "-C", str(repo), "commit", "-q", "-m", "c"],
        check=True,
        env={**os.environ, **env},
    )
    sysroot = tmp_path / "sysroot"
    (sysroot / "xwin").mkdir(parents=True)
    (sysroot / "xwin" / "file").write_text("sdk")
    refused = _run(
        "windows_cross_build.sh",
        "--source",
        str(repo),
        "--commit",
        "HEAD",
        "--image",
        "img",
        "--sysroot",
        str(sysroot),
        "--sysroot-digest",
        "0" * 64,
        "--cache",
        str(tmp_path / "cache"),
        "--out",
        str(tmp_path / "out"),
        "--builder",
        "builder-1",
    )
    assert refused.returncode == 1
    assert "SYSROOT_DIGEST_MISMATCH" in refused.stderr


@pytest.mark.spec("MEDULLA-CONTRACT-R070.5")
def test_the_inside_script_builds_offline_with_flags_off_the_encoded_variable() -> None:
    text = (BUILDERS / "windows_cross_inside.sh").read_text()
    assert "CARGO_NET_OFFLINE=true" in text
    assert "unset CARGO_ENCODED_RUSTFLAGS RUSTFLAGS" in text
    assert "BREPRO_MISSING" in text
    assert 'MEDULLA_CARGO_BUILD="cargo xwin build"' in text
    build = (BUILDERS / "windows_cross_build.sh").read_text()
    assert "--network none" in build and "--cap-drop all" in build
    assert "--accept-microsoft-licence" not in build


@pytest.mark.spec("MEDULLA-CONTRACT-R070.6")
def test_symbols_of_a_windows_target_split_by_the_target_not_the_host(
    tmp_path: Path,
) -> None:
    binary = tmp_path / "medulla-server.exe"
    binary.write_bytes(b"MZ")
    (tmp_path / "medulla-server.pdb").write_bytes(b"pdb")
    out = tmp_path / "symbols"
    script = ROOT / "scripts" / "split_release_symbols.sh"
    split = subprocess.run(
        ["bash", str(script), str(binary), str(out)],
        capture_output=True,
        text=True,
        env={**os.environ, "MEDULLA_SYMBOL_TARGET": "x86_64-pc-windows-msvc"},
        check=False,
    )
    assert split.returncode == 0, split.stderr
    assert (out / "medulla-server.pdb").read_bytes() == b"pdb"
    assert binary.read_bytes() == b"MZ"  # a PE needs no strip: it carries no debug data
    missing = tmp_path / "other.exe"
    missing.write_bytes(b"MZ")
    refused = subprocess.run(
        ["bash", str(script), str(missing), str(out)],
        capture_output=True,
        text=True,
        env={**os.environ, "MEDULLA_SYMBOL_TARGET": "x86_64-pc-windows-msvc"},
        check=False,
    )
    assert refused.returncode == 1 and "no .pdb next to" in refused.stderr
    unknown = subprocess.run(
        ["bash", str(script), str(binary), str(out)],
        capture_output=True,
        text=True,
        env={**os.environ, "MEDULLA_SYMBOL_TARGET": "wasm32-unknown-unknown"},
        check=False,
    )
    assert unknown.returncode == 1 and "unsupported symbol target" in unknown.stderr


def _artifacts(root: Path, wheel: bytes, server: bytes) -> list[Path]:
    dirs = []
    for name, data in (("wheel", wheel), ("server", server), ("symbols", b"sym")):
        directory = root / name
        directory.mkdir(parents=True)
        (directory / f"{name}.bin").write_bytes(data)
        dirs.append(directory)
    return dirs


def _receipt(tmp_path: Path, label: str, wheel: bytes = b"w", server: bytes = b"s"):
    receipts = _load("job_receipt")
    log = tmp_path / f"{label}.log"
    log.write_text("log")
    dirs = _artifacts(tmp_path / label, wheel, server)
    argv = [
        "receipt",
        "--target",
        "x86_64-pc-windows-msvc",
        "--source-commit",
        "c" * 40,
        "--source-tree",
        "t" * 40,
        "--toolchain-digest",
        "d" * 64,
        "--builder",
        "b1",
        "--pass",
        label,
        "--log",
        str(log),
        "--artifacts",
        *map(str, dirs),
        "--out",
        str(tmp_path / f"{label}.json"),
        "--time",
        "2026-12-17T00:00:00Z",
    ]
    assert receipts.main(argv) == 0
    return receipts, tmp_path / f"{label}.json"


@pytest.mark.spec("MEDULLA-CONTRACT-R070.9")
def test_two_builds_of_one_input_are_equal_and_a_differing_digest_is_named(
    tmp_path: Path,
) -> None:
    receipts, first = _receipt(tmp_path, "primary")
    _, same = _receipt(tmp_path, "reproduction")
    assert receipts.main(["compare", str(first), str(same)]) == 0
    _, different = _receipt(tmp_path, "third", server=b"other")
    assert receipts.main(["compare", str(first), str(different)]) == 1
    problems = receipts.compare(first, different)
    assert any(
        p.startswith("ARTIFACT_DIGEST_DIFFERS: server/server.bin") for p in problems
    )


@pytest.mark.spec("MEDULLA-CONTRACT-R070.5")
def test_the_receipt_holds_digests_and_names_only(tmp_path: Path) -> None:
    receipts, path = _receipt(tmp_path, "primary")
    record = json.loads(path.read_text())
    assert tuple(record) == receipts.RECEIPT_FIELDS
    assert record["kind"] == "build" and record["result"] == "passed"
    assert {m["name"] for m in record["artifact_set"]} == {
        "wheel/wheel.bin",
        "server/server.bin",
        "symbols/symbols.bin",
    }
    assert str(tmp_path) not in path.read_text()
    empty = tmp_path / "empty"
    empty.mkdir()
    with pytest.raises(SystemExit, match="ARTIFACT_SET_EMPTY"):
        receipts.artifact_set([empty])


@pytest.mark.spec("MEDULLA-CONTRACT-R070.8")
def test_a_smoke_that_stopped_half_way_never_reads_as_a_pass(tmp_path: Path) -> None:
    smoke = _load("smoke_receipt")
    wheel = tmp_path / "medulla-1.0.0-py3-none-win_amd64.whl"
    wheel.write_bytes(b"w")
    full = "\n".join(f"SMOKE:{name}:PASS:ok" for name in smoke.EXPECTED_CHECKS)
    good = smoke.build_receipt(full + "\nSMOKE_RESULT:PASS\n", wheel, "g" * 64, 0)
    assert good["result"] == "passed"
    half = "\n".join(f"SMOKE:{name}:PASS:ok" for name in smoke.EXPECTED_CHECKS[:4])
    crashed = smoke.build_receipt(half + "\n", wheel, "g" * 64, 0)
    assert crashed["result"] == "failed" and crashed["missing_checks"]
    failing = full.replace("server-version:PASS", "server-version:FAIL")
    bad = smoke.build_receipt(failing + "\nSMOKE_RESULT:FAIL\n", wheel, "g" * 64, 0)
    assert bad["failed_checks"] == ["server-version"]
    killed = smoke.build_receipt(full + "\nSMOKE_RESULT:PASS\n", wheel, "g" * 64, 137)
    assert killed["result"] == "failed"


@pytest.mark.spec("MEDULLA-CONTRACT-R070.8")
def test_the_vm_script_refuses_a_non_windows_wheel_and_a_wrong_golden_digest(
    tmp_path: Path,
) -> None:
    golden = tmp_path / "golden.qcow2"
    golden.write_bytes(b"g")
    common = [
        "--golden",
        str(golden),
        "--golden-digest",
        "0" * 64,
        "--wheelhouse",
        str(tmp_path),
        "--out",
        str(tmp_path / "out"),
    ]
    linux = _run(
        "windows_vm_smoke.sh",
        "--wheel",
        "medulla-1-py3-none-manylinux_2_28_x86_64.whl",
        *common,
    )
    assert linux.returncode == 1 and "WHEEL_NOT_WINDOWS" in linux.stderr
    windows = _run(
        "windows_vm_smoke.sh", "--wheel", "medulla-1-py3-none-win_amd64.whl", *common
    )
    assert windows.returncode == 1 and "GOLDEN_DIGEST_MISMATCH" in windows.stderr


def _winvm(tmp_path: Path, *args: str, env: dict[str, str] | None = None):
    return subprocess.run(
        ["bash", str(BUILDERS / "winvm"), *args],
        capture_output=True,
        text=True,
        check=False,
        env={
            **os.environ,
            "WINVM_HOME": str(tmp_path / "state"),
            "WINVM_CONFIG": str(tmp_path / "no-config"),
            **(env or {}),
        },
    )


@pytest.mark.spec("MEDULLA-CONTRACT-R070.8")
def test_winvm_refuses_what_it_must_and_reports_an_empty_state(tmp_path: Path) -> None:
    status = _winvm(tmp_path, "status")
    assert status.returncode == 0 and "none (run 'winvm create')" in status.stdout
    assert "not running" in status.stdout
    purge = _winvm(tmp_path, "purge")
    assert purge.returncode == 1 and "purge --yes" in purge.stderr
    linux = _winvm(tmp_path, "run", str(tmp_path / "x-manylinux_2_28_x86_64.whl"))
    assert linux.returncode == 1  # a missing file is refused before anything starts
    (tmp_path / "m-1-cp39-abi3-manylinux_2_28_x86_64.whl").write_bytes(b"w")
    named = _winvm(
        tmp_path, "run", str(tmp_path / "m-1-cp39-abi3-manylinux_2_28_x86_64.whl")
    )
    assert named.returncode == 1 and "WHEEL_NOT_WINDOWS" in named.stderr
    too_big = _winvm(tmp_path, "create", env={"WINVM_CPUS": "64"})
    assert too_big.returncode == 1 and "LIMIT_EXCEEDED" in too_big.stderr
    down = _winvm(tmp_path, "down")
    assert down.returncode == 0 and "no VM running" in down.stdout


@pytest.mark.spec("MEDULLA-CONTRACT-R070.8")
def test_winvm_refuses_a_second_concurrent_call(tmp_path: Path) -> None:
    import fcntl

    state = tmp_path / "state"
    state.mkdir()
    with (state / "lock").open("w") as held:
        fcntl.flock(held, fcntl.LOCK_EX | fcntl.LOCK_NB)
        second = _winvm(tmp_path, "purge", "--yes")
    assert second.returncode == 1 and "BUSY" in second.stderr
