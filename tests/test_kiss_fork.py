"""The kiss fork pin: CI installs exactly the probed rev, and the probe
rejects the crates.io 0.4.12 build that prints the same version line."""

from __future__ import annotations

import importlib.util
import sys
from pathlib import Path

import pytest

REPO = Path(__file__).resolve().parents[1]


def _load_kiss_fork():
    spec = importlib.util.spec_from_file_location(
        "medulla_kiss_fork", REPO / "scripts/kiss_fork.py"
    )
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


kiss_fork = _load_kiss_fork()
pytestmark = pytest.mark.no_engine

UPSTREAM = "#!/bin/sh\necho 'missing module helper declared from src/a.rs'\nexit 1\n"
FORK = "#!/bin/sh\ntest -f src/a/tests/helper.rs || exit 3\necho 'NO VIOLATIONS'\n"


def _fake(tmp_path: Path, body: str) -> str:
    binary = tmp_path / "kiss"
    binary.write_text(body, encoding="utf-8")
    binary.chmod(0o755)
    return str(binary)


def test_probe_rejects_the_upstream_build(tmp_path: Path) -> None:
    with pytest.raises(kiss_fork.NotForkBuild, match="not the pinned kiss fork"):
        kiss_fork.require_fork_build(_fake(tmp_path, UPSTREAM))
    assert kiss_fork.main([_fake(tmp_path, UPSTREAM)]) == 2


# spec: MEDULLA-CONTRACT-R012
@pytest.mark.spec("MEDULLA-CONTRACT-R012")
def test_probe_accepts_a_build_that_resolves_the_inline_module(tmp_path: Path) -> None:
    kiss_fork.require_fork_build(_fake(tmp_path, FORK))
    assert kiss_fork.main([_fake(tmp_path, FORK)]) == 0


def test_installer_and_gates_probe_exactly_the_pinned_fork_rev() -> None:
    install = (REPO / "scripts" / "install_scanners.sh").read_text(encoding="utf-8")
    assert f"--git {kiss_fork.KISS_FORK_GIT} --rev {kiss_fork.KISS_FORK_REV}" in install
    assert "--version 0.4.12" not in install
    assert 'kiss_fork.py" "$root/$name/bin/$bin"' in install
    census = (REPO / "scripts" / "check_kiss_census.py").read_text(encoding="utf-8")
    assert "require_fork_build" in census
    staged = (REPO / "scripts" / "check_kiss_staged.sh").read_text(encoding="utf-8")
    assert "scripts/kiss_fork.py" in staged


def _load_census():
    sys.path.insert(0, str(REPO / "scripts"))
    try:
        spec = importlib.util.spec_from_file_location(
            "medulla_check_kiss_census", REPO / "scripts/check_kiss_census.py"
        )
        assert spec is not None and spec.loader is not None
        module = importlib.util.module_from_spec(spec)
        sys.modules[spec.name] = module
        spec.loader.exec_module(module)
    finally:
        sys.path.remove(str(REPO / "scripts"))
    return module


@pytest.mark.spec("MEDULLA-CONTRACT-R012")
def test_the_census_universe_excludes_vendored_crates(monkeypatch) -> None:
    """Vendored third-party crates are not parsed by the whole-tree run."""
    census = _load_census()
    assert "vendor" in census.OUT_OF_UNIVERSE
    command = census.census_command("kiss", census.OUT_OF_UNIVERSE)
    assert command[command.index("--ignore") + 1] == "vendor"
    seen: list[list[str]] = []
    monkeypatch.setattr(census, "_resolve_binary", lambda raw: "kiss")
    monkeypatch.setattr(census, "_require_pinned_version", lambda b, e: None)
    monkeypatch.setattr(census, "_manifest", lambda env: ["src/lib.rs"])
    monkeypatch.setattr(census, "untracked_rust_sources", lambda: ["crates/x/y.rs"])

    def record(binary, roots, ignored, env):
        seen.append(ignored)
        return set()

    monkeypatch.setattr(census, "union_census", record)
    assert census.main() == 0
    assert seen == [["vendor", "crates/x/y.rs"]]
