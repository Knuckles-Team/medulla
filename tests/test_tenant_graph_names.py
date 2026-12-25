"""The client builds the name of a tenant's graph as the engine does."""

import json
from pathlib import Path

import pytest

from medulla.tenancy import tenant_graph_name

pytestmark = [
    pytest.mark.no_engine,
    pytest.mark.spec("MEDULLA-IDENTITY-R765.11"),
]

SHARED = json.loads(
    (Path(__file__).parent / "fixtures" / "tenant_graph_names.json").read_text()
)


def test_a_tenant_id_and_its_graph_name_belong_to_each_other() -> None:
    built = [tenant_graph_name(row["tenant"], row["base"]) for row in SHARED["names"]]
    assert built == [row["name"] for row in SHARED["names"]]
    assert len(set(built)) == len(built)


@pytest.mark.parametrize("row", SHARED["refused"])
def test_a_name_is_refused_and_never_cut(row: dict) -> None:
    with pytest.raises(ValueError, match="graph name"):
        tenant_graph_name(row["tenant"] * row.get("repeat", 1), row["base"])
