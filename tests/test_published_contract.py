"""The published contract changes only where the release record says so.

spec: MEDULLA-CONTRACT-R081.4
"""

from __future__ import annotations

import hashlib
import importlib.util
import sys
import zipfile
from pathlib import Path

import pytest

SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "check_published_contract.py"
pytestmark = pytest.mark.no_engine


@pytest.fixture(scope="module")
def check():
    spec = importlib.util.spec_from_file_location("check_published_contract", SCRIPT)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


BASE = """
class Color(str, Enum):
    red = "red"
    blue = "blue"

class Row(BaseModel):
    status: str
    color: Color

class Answer(BaseModel):
    rows: list[Row]

class MethodReadParams(BaseModel):
    color: Color
    limit: int = 1
"""


def _differences(check, tree: str) -> set[str]:
    old = check.models_of({"medulla/generated/models.py": BASE})
    new = check.models_of({"medulla/generated/models.py": tree})
    return check.differences(old, new)


def test_an_unchanged_tree_has_no_difference(check):
    assert _differences(check, BASE) == set()


def test_a_renamed_class_and_a_field_alias_are_not_differences(check):
    tree = BASE.replace("Row", "Line").replace(
        "status: str", 'outcome: str = Field(..., alias="status")'
    )
    assert _differences(check, tree) == set()


# spec: MEDULLA-CONTRACT-R081.4
def test_what_breaks_an_older_client_is_named(check):
    tree = (
        BASE.replace("    status: str\n", "    outcome: str\n")
        .replace('    blue = "blue"\n', "")
        .replace("limit: int = 1", "limit: int\n    scope: str")
    )
    assert _differences(check, tree) == {
        "answer Row.status removed",
        "request MethodReadParams.color value blue removed",
        "request MethodReadParams.limit required",
        "request MethodReadParams.scope required",
    }


def test_a_change_of_a_renamed_class_names_both(check):
    tree = BASE.replace("Row", "Line").replace("    status: str\n", "")
    assert _differences(check, tree) == {"answer Row as Line.status removed"}


def test_a_new_answer_field_and_a_new_value_are_left_to_the_notes(check):
    tree = BASE.replace('blue = "blue"', 'blue = "blue"\n    green = "green"')
    tree = tree.replace("    status: str\n", "    status: str\n    note: str = ''\n")
    assert _differences(check, tree) == set()


def test_the_record_must_match_and_the_notes_must_name_the_call(check):
    record = {
        "accepted": [{"call": "Read", "changes": ["gone", "kept"]}],
        "model_only": [],
    }
    assert check.findings(record, {"kept", "new"}, "nothing") == [
        "not recorded: new",
        "recorded but gone: gone",
        "the upgrade notes do not name `Read`",
    ]
    notes = check.upgrade_notes("## Upgrading to 1\n`Read`\n\n## Other\n")
    assert check.findings(record, {"gone", "kept"}, notes) == []


def test_a_wheel_with_another_digest_is_refused(check, tmp_path):
    wheel = tmp_path / "w.whl"
    with zipfile.ZipFile(wheel, "w") as archive:
        archive.writestr("medulla/generated/models.py", BASE)
    with pytest.raises(SystemExit):
        check.wheel_sources(wheel, "0" * 64)
    digest = hashlib.sha256(wheel.read_bytes()).hexdigest()
    assert list(check.wheel_sources(wheel, digest)) == ["medulla/generated/models.py"]


def _as_package(root: Path, *parts: str) -> None:
    """A checkout whose models are a package with one module for each part."""
    package = root / "medulla" / "generated" / "models"
    package.mkdir(parents=True)
    names = "from .part_0 import Color\n"
    (package / "__init__.py").write_text(names, encoding="utf-8")
    for number, part in enumerate(parts):
        (package / f"part_{number}.py").write_text(part, encoding="utf-8")


def _parts() -> list[str]:
    return [f"class {part}" for part in BASE.split("class ")[1:]]


@pytest.mark.parametrize(
    ("before", "after", "difference"),
    [
        ("", "", set()),
        ("    status: str\n", "", {"answer Row.status removed"}),
        (
            "class MethodReadParams(BaseModel):",
            "class MethodOtherParams(BaseModel):",
            {"request MethodReadParams removed"},
        ),
    ],
    ids=["the same", "a field is missing", "a class is missing"],
)
def test_the_models_of_a_package_are_compared_like_those_of_one_file(
    check, tmp_path, before, after, difference
):
    _as_package(tmp_path, *(part.replace(before, after) for part in _parts()))
    old = check.models_of({"medulla/generated/models.py": BASE})
    new = check.models_of(check.tree_sources(tmp_path))
    assert check.differences(old, new) == difference
