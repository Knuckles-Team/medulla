"""MEDULLA-CONTRACT-R075.1: every local hook declares its inputs or is volatile."""

from __future__ import annotations

import subprocess
from pathlib import Path

import pytest
import tomllib
import yaml

pytestmark = pytest.mark.no_engine

ROOT = Path(__file__).resolve().parents[1]
KEYS = {"files", "config", "tools", "env", "commands", "volatile", "max_age_days"}


def _undeclared(config: dict, inputs: dict) -> list[str]:
    """`RESULT_KEY_UNDECLARED: <id>` for each local hook without a table."""
    return [
        f"RESULT_KEY_UNDECLARED: {hook['id']}"
        for repo in config["repos"]
        if repo["repo"] == "local"
        for hook in repo["hooks"]
        if hook["id"] not in inputs
    ]


def _load() -> tuple[dict, dict]:
    config = yaml.safe_load((ROOT / ".config/pre-commit.yaml").read_text("utf-8"))
    inputs = tomllib.loads((ROOT / ".config/check-inputs.toml").read_text("utf-8"))[
        "checks"
    ]
    return config, inputs


@pytest.mark.spec("MEDULLA-CONTRACT-R075.1")
def test_every_local_hook_declares_inputs_or_is_volatile_or_third_party() -> None:
    config, inputs = _load()
    assert _undeclared(config, inputs) == []
    for name, table in inputs.items():
        assert set(table) <= KEYS, (name, set(table) - KEYS)
        if table.get("volatile"):
            assert set(table) == {"volatile"}, name
        else:
            assert table.get("files") or table.get("commands"), name


@pytest.mark.spec("MEDULLA-CONTRACT-R075.1")
def test_a_local_hook_without_a_table_is_named() -> None:
    config, inputs = _load()
    assert _undeclared(config, {k: v for k, v in inputs.items() if k != "uv-lock"}) == [
        "RESULT_KEY_UNDECLARED: uv-lock"
    ]


@pytest.mark.spec("MEDULLA-CONTRACT-R075.1")
def test_the_file_loads_through_the_pipelines_declaration_loader() -> None:
    """The runner's own loader accepts every table, so the file cannot drift from it."""
    code = (
        "import sys\n"
        "from pathlib import Path\n"
        "from pipelines_hooks.results.declarations import load_declarations\n"
        "loaded = load_declarations(Path(sys.argv[1]))\n"
        "print(len(loaded))\n"
    )
    result = subprocess.run(
        [
            "uvx",
            "--from",
            "git+https://github.com/Knuckles-Team/pipelines@main",
            "python",
            "-I",
            "-c",
            code,
            str(ROOT),
        ],
        capture_output=True,
        text=True,
        timeout=600,
        check=False,
    )
    assert result.returncode == 0, result.stderr
    assert int(result.stdout.strip()) == len(_load()[1])
