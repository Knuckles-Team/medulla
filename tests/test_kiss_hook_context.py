"""Regression tests for the changed-Rust KISS hook's process context."""

from __future__ import annotations

import os
import shutil
import stat
import subprocess
from pathlib import Path

import pytest

REPO = Path(__file__).resolve().parents[1]
HOOK = REPO / "scripts/check_kiss_staged.sh"
KISS_VERSION = "0.4.12"
pytestmark = pytest.mark.no_engine


def _temporary_kiss(path: Path, log: Path) -> None:
    path.write_text(
        "#!/bin/sh\n"
        f"printf '%s\\n' \"$PWD\" >> '{log}'\n"
        "if [ \"$1\" = '--version' ]; then\n"
        f"  printf 'kiss {KISS_VERSION}\\n'\n"
        "  exit 0\n"
        "fi\n"
        "if [ \"$1\" = 'check' ]; then\n"
        "  printf 'NO VIOLATIONS\\n'\n"
        "  exit 0\n"
        "fi\n"
        "exit 2\n",
        encoding="utf-8",
    )
    path.chmod(path.stat().st_mode | stat.S_IXUSR)


# Everything the hook reads from the resolved work tree: the policy inputs
# it materializes checks, the staged authorities it imports, the KISS
# config, and the Rust roots it walks for the module closure.
_HOOK_INPUTS = (
    "pyproject.toml",
    ".config/kiss.toml",
    "scripts/check_kiss_staged.sh",
    "scripts/scanner_contract.py",
    "scripts/kiss_fork.py",
    "scripts/kiss_config_keys.py",
    "scripts/kiss_diff_scope.py",
    "scripts/rust_module_tree.py",
    "scripts/rust_lexer.py",
)


def _hook_work_tree(tmp_path: Path) -> tuple[Path, Path]:
    """The git work tree the hook must resolve, and the hook script to run.

    In a real checkout that is this repository and its hook. A git archive
    extract (lane runs, source tarballs) carries no ``.git``, and the hook
    refuses to run outside a git work tree: it resolves its root from its
    own location, so no environment variable can stand in for the missing
    repository. Build an equivalent private work tree from the checkout's
    own files instead, so root discovery, the staged-index diff and the
    materialization are exercised identically: every path the hook reads is
    present there as a committed blob.
    """
    if (REPO / ".git").exists():
        return REPO, HOOK

    fixture = tmp_path / "checkout"
    for relative in _HOOK_INPUTS:
        target = fixture / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(REPO / relative, target)
    shutil.copytree(REPO / "src", fixture / "src")
    subprocess.run(["git", "init", "-q"], cwd=fixture, check=True)
    subprocess.run(
        [
            "git",
            "add",
            "--",
            "pyproject.toml",
            ".config/kiss.toml",
            "scripts",
            "src",
        ],
        cwd=fixture,
        check=True,
    )
    subprocess.run(
        [
            "git",
            "-c",
            "user.name=medulla-test",
            "-c",
            "user.email=test@medulla.invalid",
            "commit",
            "-q",
            "--no-verify",
            "-m",
            "kiss hook fixture",
        ],
        cwd=fixture,
        check=True,
    )
    return fixture, fixture / "scripts/check_kiss_staged.sh"


def test_hook_resolves_its_worktree_when_called_outside_checkout(
    tmp_path: Path,
) -> None:
    """The hook must retain changed-file checking outside the caller's cwd."""

    kiss = tmp_path / "kiss"
    log = tmp_path / "kiss.cwd"
    _temporary_kiss(kiss, log)

    # Build a private staged index containing one Rust path without changing
    # this checkout's index or worktree.  The fake KISS binary makes the test
    # independent of optional scanner installation while still proving that
    # the changed-file invocation runs from the resolved repository root.
    root, hook = _hook_work_tree(tmp_path)
    index = tmp_path / "index"
    env = os.environ.copy()
    env.update(
        {
            "GIT_INDEX_FILE": str(index),
            "GIT_DIR": str(root / ".git"),
            "GIT_WORK_TREE": str(tmp_path),
            "GIT_COMMON_DIR": str(root / ".git"),
            "KISS_BIN": str(kiss),
        }
    )
    index_env = {
        key: value
        for key, value in env.items()
        if not key.startswith("GIT_") or key == "GIT_INDEX_FILE"
    }
    subprocess.run(
        ["git", "read-tree", "HEAD"],
        cwd=root,
        env=index_env,
        check=True,
    )
    source_blob = subprocess.run(
        ["git", "rev-parse", "HEAD:src/lib.rs"],
        cwd=root,
        env=index_env,
        check=True,
        capture_output=True,
        text=True,
    ).stdout.strip()
    subprocess.run(
        [
            "git",
            "update-index",
            "--add",
            "--cacheinfo",
            f"100644,{source_blob},src/main.rs",
        ],
        cwd=root,
        env=index_env,
        check=True,
    )
    for authority in (
        "scripts/rust_module_tree.py",
        "scripts/rust_lexer.py",
        "scripts/kiss_diff_scope.py",
        "scripts/kiss_fork.py",
        "scripts/kiss_config_keys.py",
    ):
        blob = subprocess.run(
            ["git", "hash-object", "-w", authority],
            cwd=root,
            env=index_env,
            check=True,
            capture_output=True,
            text=True,
        ).stdout.strip()
        subprocess.run(
            [
                "git",
                "update-index",
                "--add",
                "--cacheinfo",
                f"100644,{blob},{authority}",
            ],
            cwd=root,
            env=index_env,
            check=True,
        )

    result = subprocess.run(
        ["bash", str(hook)],
        cwd=tmp_path,
        env=env,
        check=False,
        capture_output=True,
        text=True,
    )

    assert result.returncode == 0, result.stderr
    assert "src/main.rs" in result.stdout
    assert (
        "kiss(staged): 0 attributable violation(s) across 1 changed file(s)"
        in result.stdout
    )
    cwds = log.read_text(encoding="utf-8").splitlines()
    assert cwds
    # The `--version` probe runs at the repository root.  The `check` invocation
    # deliberately runs inside the private staged-source tree the hook
    # materializes, so the scanner reads the bytes that will be committed rather
    # than the working tree.  Neither may ever be the caller's cwd.
    assert str(root) in cwds
    assert str(tmp_path) not in cwds
