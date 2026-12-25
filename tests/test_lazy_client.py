"""The Python client loads its service modules when they are first used."""

from __future__ import annotations

import ast
import inspect
import subprocess
import sys
from pathlib import Path
from types import ModuleType

import pytest

import medulla
from medulla import generated
from medulla.generated._runtime import SendersByMethod

pytestmark = [pytest.mark.no_engine, pytest.mark.spec("MEDULLA-CONTRACT-R120")]

PACKAGE = Path(medulla.__file__).parent
#: What ``medulla.generated`` needs to name and check a call; no model is among them.
LIGHT = {"medulla.generated", "medulla.generated._ids", "medulla.generated._runtime"}


def _loaded_after(code: str) -> set[str]:
    """The modules of the client that a new process holds after ``code``."""
    say = "print(*(m for m in sys.modules if m.split('.')[0] == 'medulla'))"
    done = subprocess.run(
        [sys.executable, "-c", f"import sys\n{code}\n{say}"],
        capture_output=True,
        text=True,
        check=True,
        cwd=PACKAGE.parent,
    )
    return set(done.stdout.split())


def test_the_import_loads_neither_models_nor_service_modules() -> None:
    assert _loaded_after("import medulla") == {"medulla"}
    client = _loaded_after("from medulla import MedullaClient, SyncMedullaClient")
    assert {m for m in client if m.startswith("medulla.generated")} == LIGHT


def test_one_service_loads_without_the_others() -> None:
    loaded = _loaded_after(
        "import medulla\nmedulla.generated.compute.send_vf2_subgraph_match"
    )
    services = {f"medulla.generated.{name}" for name in generated._SERVICES}
    assert loaded & services == {"medulla.generated.compute", "medulla.generated.solve"}


def test_two_threads_that_use_a_name_first_get_the_same_class() -> None:
    _loaded_after(
        "import medulla, threading\n"
        "from concurrent.futures import ThreadPoolExecutor\n"
        "together = threading.Barrier(8)\n"
        "def use(_):\n"
        "    together.wait()\n"
        "    return medulla.ConnectorPackClient, medulla.generated.query\n"
        "with ThreadPoolExecutor(8) as pool:\n"
        "    assert len(set(pool.map(use, range(8)))) == 1\n"
    )


@pytest.mark.parametrize("module", [medulla, generated])
def test_an_unknown_name_is_refused_as_in_any_module(module: ModuleType) -> None:
    unknown = "nothing"
    with pytest.raises(AttributeError, match="has no attribute 'nothing'"):
        getattr(module, unknown)
    with pytest.raises(ImportError, match="cannot import name 'nothing'"):
        exec(f"from {module.__name__} import nothing")


@pytest.mark.parametrize("module", [medulla, generated])
def test_every_public_name_is_listed_and_can_be_imported(module: ModuleType) -> None:
    assert set(module.__all__) <= set(dir(module))
    names: dict[str, object] = {}
    exec(f"from {module.__name__} import *", names)
    assert set(module.__all__) <= names.keys()


@pytest.mark.parametrize("module", [medulla, generated])
def test_a_type_checker_sees_every_name_that_is_loaded_later(
    module: ModuleType,
) -> None:
    """What the type checker imports and what loads at run time is one list."""
    tree = ast.parse(Path(inspect.getfile(module)).read_text())
    branch = next(
        node
        for node in tree.body
        if isinstance(node, ast.If) and ast.unparse(node.test) == "TYPE_CHECKING"
    )
    seen = {
        (alias.asname or alias.name): node.module
        for node in branch.body
        if isinstance(node, ast.ImportFrom)
        for alias in node.names
    }
    if module is medulla:
        assert seen == medulla._PLACES
    else:
        assert seen.keys() == generated._SERVICES


def test_every_method_has_a_sender_and_a_test_can_replace_one() -> None:
    assert all(callable(send) for send in generated.SEND_BY_METHOD.values())
    senders = SendersByMethod(
        "medulla.generated", {"Vf2": "compute.vf2_subgraph_match"}
    )
    assert senders["Vf2"] is generated.compute.send_vf2_subgraph_match
    assert senders.get("Other") is None and "Other" not in senders
    senders["Vf2"] = replaced = generated.compute.send_vf2_subgraph_match
    assert senders["Vf2"] is replaced and len(senders) == 1
    del senders["Vf2"]
    assert list(senders) == []


def test_the_typed_parts_of_a_client_are_built_once() -> None:
    client = medulla.MedullaClient.__new__(medulla.MedullaClient)
    assert client.connector_packs is client.connector_packs
    assert isinstance(client.connector_packs, medulla.ConnectorPackClient)
    assert isinstance(client.fleet_catalog, medulla.FleetCatalogClient)
    assert isinstance(client.policy_evolution, medulla.PolicyEvolutionClient)
