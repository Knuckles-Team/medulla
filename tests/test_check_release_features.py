"""The check that no code behind a feature is lost from a shipped build."""

from __future__ import annotations

import importlib.util
import shutil
import sys
from pathlib import Path

import pytest

pytestmark = pytest.mark.no_engine

ROOT = Path(__file__).resolve().parents[1]
_SPEC = importlib.util.spec_from_file_location(
    "check_release_features", ROOT / "scripts" / "check_release_features.py"
)
assert _SPEC and _SPEC.loader
gate = importlib.util.module_from_spec(_SPEC)
sys.modules["check_release_features"] = gate
_SPEC.loader.exec_module(gate)

SPLIT = "medulla-server-request-context"


@pytest.fixture
def tree(tmp_path: Path) -> Path:
    """The manifests and sources that the check reads."""
    for name in ("Cargo.toml", "pyproject.toml"):
        shutil.copy(ROOT / name, tmp_path / name)
    script = tmp_path / gate.SERVER_SCRIPT
    script.parent.mkdir()
    shutil.copy(ROOT / gate.SERVER_SCRIPT, script)
    for name in ("src", "crates"):
        shutil.copytree(
            ROOT / name,
            tmp_path / name,
            ignore=lambda folder, names: [
                n
                for n in names
                if not (Path(folder) / n).is_dir()
                and not n.endswith(".rs")
                and n != "Cargo.toml"
            ],
        )
    return tmp_path


def _drop(tree: Path, manifest: str, entry: str) -> None:
    path = tree / manifest
    text = path.read_text(encoding="utf-8")
    assert entry in text
    path.write_text(text.replace(f', "{entry}"', ""), encoding="utf-8")


# spec: MEDULLA-CONTRACT-R066.7
def test_every_guarded_feature_reaches_the_shipped_builds() -> None:
    assert gate.findings(ROOT) == []


# spec: MEDULLA-CONTRACT-R066.7
@pytest.mark.parametrize(
    ("manifest", "entry", "finding"),
    [
        (
            "crates/medulla-server-api/Cargo.toml",
            f"{SPLIT}/broker",
            f"server: {SPLIT} guards code with broker and does not get it",
        ),
        (
            "crates/medulla-protocol-types/Cargo.toml",
            "medulla-work-types/program-optimization",
            "client codec: no crate gets program-optimization",
        ),
    ],
)
def test_a_feature_that_a_split_left_behind_is_refused(
    tree: Path, manifest: str, entry: str, finding: str
) -> None:
    assert gate.findings(tree) == []
    _drop(tree, manifest, entry)
    assert [line for line in gate.findings(tree) if line.startswith(finding)]


# spec: MEDULLA-CONTRACT-R066.7
def test_a_shipped_build_with_a_test_feature_is_refused(tree: Path) -> None:
    path = tree / gate.SERVER_SCRIPT
    text = path.read_text(encoding="utf-8")
    path.write_text(text.replace("full,", "full,test-support,"), encoding="utf-8")
    manifest = tree / "Cargo.toml"
    text = manifest.read_text(encoding="utf-8")
    line = "\ntest-support = ["
    assert line in text
    manifest.write_text(
        text.replace(line, f'{line}"{SPLIT}/test-support", '), encoding="utf-8"
    )
    assert f"server: {SPLIT} is built with test-support" in gate.findings(tree)


# spec: MEDULLA-CONTRACT-R074
def test_a_crate_of_the_server_that_is_also_a_cdylib_is_refused(tree: Path) -> None:
    path = tree / "crates/medulla-numeric/Cargo.toml"
    text = path.read_text(encoding="utf-8")
    one = 'crate-type = ["rlib"]'
    assert one in text
    path.write_text(text.replace(one, 'crate-type = ["cdylib", "rlib"]'), "utf-8")
    assert [
        line for line in gate.findings(tree) if "medulla-numeric is a cdylib" in line
    ]


# spec: MEDULLA-CONTRACT-R066.7
def test_an_exception_without_need_is_refused(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setitem(gate.LEFT_OUT, "no-such-feature", "a reason")
    assert gate.findings(ROOT) == ["LEFT_OUT names no-such-feature without need"]
