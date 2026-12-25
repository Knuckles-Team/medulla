"""MEDULLA-CONTRACT-R082: validation builds use the validate profile,
release artifacts use release.
"""

from __future__ import annotations

import dataclasses
from pathlib import Path

import pytest
import tomllib

pytestmark = pytest.mark.no_engine

ROOT = Path(__file__).resolve().parents[1]


# spec: MEDULLA-CONTRACT-R082
@pytest.mark.spec("MEDULLA-CONTRACT-R082")
def test_validate_profile_settings_and_the_release_path_unchanged() -> None:
    profile = tomllib.loads((ROOT / "Cargo.toml").read_text())["profile"]
    validate = profile["validate"]
    # Cargo requires an explicit inherits on custom profiles; dev semantics,
    # with every artifact-shaping key overridden below.
    assert validate["inherits"] == "dev"
    # Dev-semantics speed ...
    assert validate["opt-level"] == 1
    assert validate["lto"] is False
    assert validate["codegen-units"] == 256
    assert validate["incremental"] is True
    assert validate["debug"] == 0
    # ... with release behaviour: no debug assertions, no overflow traps.
    assert validate["debug-assertions"] is False
    assert validate["overflow-checks"] is False
    # The release/wheel artifacts keep the release profile unchanged.
    release = profile["release"]
    assert release["opt-level"] == 3
    assert release["lto"] == "thin"
    assert release["codegen-units"] == 1
    assert release["strip"] is True
    assert release["panic"] == "unwind"


def _spec(module):
    return module.KernelSpec(
        module="numeric",
        crate="medulla-numeric",
        injector="inject_numeric_kernel",
        marker="__kernel__",
        expected_stamp="medulla-numeric",
        script="build_numeric_kernel.py",
    )


# spec: MEDULLA-CONTRACT-R082
@pytest.mark.spec("MEDULLA-CONTRACT-R082")
def test_kernel_build_default_is_release_and_validate_uses_the_warm_target(
    load_script, monkeypatch, tmp_path
) -> None:
    module = load_script("_kernel_build")
    package = tmp_path / "package"
    package.mkdir()
    isolated = tmp_path / "isolated"
    warm = tmp_path / "warm"
    monkeypatch.setattr(module, "TARGET_PACKAGE", package)
    monkeypatch.setattr(module, "TARGET_DIR", isolated)
    monkeypatch.setattr(module.shutil, "which", lambda name: "/usr/bin/maturin")

    calls: list[tuple[list[str], dict[str, str]]] = []

    def fake_run(command, env, check):
        calls.append((command, env))
        output = Path(command[command.index("--out") + 1])
        (output / "medulla_numeric-0.0.0.stub.whl").write_bytes(b"stub")

        class _Result:
            returncode = 0

        return _Result()

    monkeypatch.setattr(module.subprocess, "run", fake_run)

    class StubInjector:
        @staticmethod
        def _find_kernel_extension(wheel):
            return (b"extension-bytes", 0o755, "numeric_stub.so")

    monkeypatch.setattr(module, "_load_injector", lambda spec: StubInjector)

    # Default: the release/wheel path is the command it always was.
    module.build_kernel(_spec(module))
    default_command, default_env = calls[0]
    assert default_command[:3] == ["maturin", "build", "--release"]
    assert default_command[default_command.index("--target-dir") + 1] == str(isolated)
    assert "CARGO_TARGET_DIR" not in default_env

    # The engine module is built for size, in the profile the wheel names for it.
    module.build_kernel(
        dataclasses.replace(_spec(module), release_profile="release-module")
    )
    module_command, module_env = calls.pop()
    assert module_command[:4] == ["maturin", "build", "--profile", "release-module"]
    assert module_command[module_command.index("--target-dir") + 1] == str(isolated)
    assert "CARGO_TARGET_DIR" not in module_env

    # --profile validate: no --release, the profile reaches cargo, and the
    # build targets the warm target directory the runner exports.
    monkeypatch.setenv("CARGO_TARGET_DIR", str(warm))
    module.build_kernel(_spec(module), "validate")
    validate_command, validate_env = calls[1]
    assert "--release" not in validate_command
    assert validate_command[validate_command.index("--profile") + 1] == "validate"
    assert validate_command[validate_command.index("--target-dir") + 1] == str(warm)
    assert "CARGO_TARGET_DIR" not in validate_env

    # main() keeps the release default and forwards an explicit --profile.
    seen: list[str] = []

    def fake_build(spec, profile="release"):
        seen.append(profile)
        artifact = package / "numeric_stub.so"
        artifact.write_bytes(b"x")
        return artifact

    monkeypatch.setattr(module, "build_kernel", fake_build)
    monkeypatch.setattr(module, "verify", lambda spec, destination: None)
    module.main(_spec(module), [])
    module.main(_spec(module), ["--profile", "validate"])
    assert seen == ["release", "validate"]
