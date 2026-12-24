"""The models of the engine contract are a package whose modules load on demand."""

from __future__ import annotations

import ast
import pickle
import subprocess
import sys
from collections import defaultdict
from collections.abc import Iterable, Mapping
from functools import cache
from graphlib import CycleError, TopologicalSorter
from pathlib import Path

import pytest

from medulla.generated import models

pytestmark = [pytest.mark.no_engine, pytest.mark.spec("MEDULLA-CONTRACT-R120")]

PACKAGE = Path(models.__file__).parent
#: It holds the union of all methods, so it may import from every module.
UNION = "method"


@cache
def _trees() -> dict[str, ast.Module]:
    return {
        path.stem: ast.parse(path.read_text(encoding="utf-8"))
        for path in PACKAGE.glob("*.py")
    }


def _defined(tree: ast.Module) -> dict[str, ast.stmt]:
    """The classes, aliases and functions of a module by name."""
    found: dict[str, ast.stmt] = {}
    for node in tree.body:
        if isinstance(node, ast.ClassDef | ast.FunctionDef):
            found[node.name] = node
        elif isinstance(node, ast.Assign) and isinstance(node.targets[0], ast.Name):
            found[node.targets[0].id] = node
    return found


def _imported(tree: ast.AST, level: int = 1) -> dict[str, str]:
    """Each name that a module takes from its neighbours, with its module."""
    return {
        alias.name: str(node.module)
        for node in ast.walk(tree)
        if isinstance(node, ast.ImportFrom) and node.level == level
        for alias in node.names
    }


def _parts() -> dict[str, ast.Module]:
    return {name: tree for name, tree in _trees().items() if name != "__init__"}


def _cycle(imports: Mapping[str, Iterable[str]]) -> list[str]:
    try:
        TopologicalSorter(imports).prepare()
    except CycleError as error:
        return list(error.args[1])
    return []


def _misplaced(parts: Mapping[str, ast.Module]) -> set[str]:
    """What breaks the rule that the head of each module states."""
    wrong = set()
    users: dict[str, set[str]] = defaultdict(set)
    for name, tree in parts.items():
        taken = _imported(tree)
        if name != UNION:
            wrong |= {
                f"{name} uses {what} of {place}"
                for what, place in taken.items()
                if not place.startswith("shared_")
            }
        for what, node in _defined(tree).items():
            names = {n.id for n in ast.walk(node) if isinstance(n, ast.Name)}
            for used in names - {what}:
                users[used].add(name)
    for name, tree in parts.items():
        if name.startswith("shared_"):
            wrong |= {
                f"{what} of {name} belongs to {', '.join(users[what]) or 'no module'}"
                for what in _defined(tree)
                if len(users[what]) < 2 and name not in users[what]
            }
    return wrong


def test_the_modules_import_each_other_without_a_cycle() -> None:
    imports = {name: set(_imported(tree).values()) for name, tree in _parts().items()}
    assert _cycle(imports) == []
    assert _cycle({"a": ["b"], "b": ["a"]})


def test_each_class_is_in_the_module_that_the_rule_names() -> None:
    assert _misplaced(_parts()) == set()


def test_a_class_in_a_wrong_module_is_named() -> None:
    row = "class Row(BaseModel): ...\n"
    page = "class Page(BaseModel):\n    rows: Row\n"
    shared = {
        "shared_rows": row,
        "graph": "from .shared_rows import Row\n" + page,
    }
    beside = {
        "graph": row,
        "query": "from .graph import Row\n" + page,
    }
    assert _misplaced({k: ast.parse(v) for k, v in shared.items()}) == {
        "Row of shared_rows belongs to graph"
    }
    assert _misplaced({k: ast.parse(v) for k, v in beside.items()}) == {
        "query uses Row of graph"
    }


def test_the_three_lists_name_every_definition_once() -> None:
    """The place for the type checker, the place at run time, and the public names."""
    root = _trees()["__init__"]
    typed = {name: f".{place}" for name, place in _imported(root).items()}
    typed |= {name: f"..{place}" for name, place in _imported(root, 2).items()}
    assert typed == models._PLACES
    named = [name for names in models._NAMES.values() for name in names]
    assert len(named) == len(set(named))
    defined = {what: f".{m}" for m, tree in _parts().items() for what in _defined(tree)}
    here = {n: p for n, p in models._PLACES.items() if not p.startswith("..")}
    assert defined == here
    assert len(models.__all__) == len(set(models.__all__))
    assert set(models.__all__) == {name for name in named if name[0] != "_"}


def _loaded_after(code: str) -> set[str]:
    """The model modules that a new process holds after ``code``."""
    say = (
        "print(*(m for m in sys.modules if m.startswith('medulla.generated.models.')))"
    )
    done = subprocess.run(
        [sys.executable, "-c", f"import sys\n{code}\n{say}"],
        capture_output=True,
        text=True,
        check=True,
        cwd=PACKAGE.parents[2],
    )
    return {name.rsplit(".", 1)[1] for name in done.stdout.split()}


def test_one_model_loads_a_small_part_of_the_modules() -> None:
    assert _loaded_after("from medulla.generated import models") == set()
    loaded = _loaded_after("from medulla.generated.models import HarnessAdoptionWrite")
    assert models._PLACES["HarnessAdoptionWrite"].removeprefix(".") in loaded
    assert len(loaded) < len(_parts()) / 8


def test_two_threads_that_use_a_model_first_get_the_same_class() -> None:
    _loaded_after(
        "import threading\n"
        "from concurrent.futures import ThreadPoolExecutor\n"
        "from medulla.generated import models\n"
        "together = threading.Barrier(8)\n"
        "def use(_):\n"
        "    together.wait()\n"
        "    return models.Method, models.HarnessAdoptionWrite\n"
        "with ThreadPoolExecutor(8) as pool:\n"
        "    assert len(set(map(repr, pool.map(use, range(8))))) == 1\n"
        "    assert len({id(m) for _, m in pool.map(use, range(8))}) == 1\n"
    )


def test_an_unknown_model_is_refused_as_in_any_module() -> None:
    unknown = "Nothing"
    with pytest.raises(AttributeError, match="has no attribute 'Nothing'"):
        getattr(models, unknown)
    with pytest.raises(ImportError, match="cannot import name 'Nothing'"):
        exec("from medulla.generated.models import Nothing")
    assert set(models.__all__) <= set(dir(models))


def test_a_model_survives_a_pickle() -> None:
    row = models.HarnessAdoptionWrite.model_construct()
    assert type(pickle.loads(pickle.dumps(row))) is models.HarnessAdoptionWrite
