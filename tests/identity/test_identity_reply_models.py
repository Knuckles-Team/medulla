"""The Python client knows every answer of the identity operations.

MEDULLA-IDENTITY-R709: the engine names each answer by its kind. A kind without a model
makes the client refuse a correct answer.
"""

from __future__ import annotations

import re
from pathlib import Path

import pytest
from pydantic import TypeAdapter

from medulla.generated import models

pytestmark = [pytest.mark.no_engine, pytest.mark.spec("MEDULLA-IDENTITY-R709")]

VIEWS = (
    Path(__file__).resolve().parents[2]
    / "crates/medulla-identity-core-types/src/identity/views.rs"
)


def _engine_kinds() -> set[str]:
    source = VIEWS.read_text().split("pub enum IdentityReply<C = ()> {", 1)[1]
    names = re.findall(r"^    ([A-Z]\w+)", source.split("\n}\n", 1)[0], re.MULTILINE)
    return {re.sub(r"(?<!^)(?=[A-Z])", "_", name).lower() for name in names}


def test_every_kind_of_answer_has_a_model() -> None:
    schema = TypeAdapter(models.IdentityReply).json_schema()
    assert set(schema["discriminator"]["mapping"]) == _engine_kinds()


@pytest.mark.parametrize("state", ["live", "revoked", "expired", "not_session_bound"])
def test_the_state_of_a_session_is_read(state: str) -> None:
    answer = {"kind": "session_liveness", "value": state}
    read = TypeAdapter(models.IdentityReply).validate_python(answer)
    assert isinstance(read, models.IdentityReplySessionLiveness)
    assert read.model_dump(mode="json") == answer


def test_a_checked_policy_is_read() -> None:
    answer = {
        "kind": "policy_compiled",
        "value": {"grants": [], "roles": [{"name": "reader", "parents": []}]},
    }
    read = TypeAdapter(models.IdentityReply).validate_python(answer)
    assert read.model_dump(mode="json") == answer
