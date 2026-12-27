"""The content of a checkpoint goes when its run has ended."""

from __future__ import annotations

import hashlib
import time
import uuid
from typing import Any

import pytest
from conftest import TEST_TENANT
from test_run_checkpoint_client import _admit_run, _store_memory_document, served_client

from medulla.client import EngineResponseError

pytestmark = [
    pytest.mark.no_engine,
    pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R028.1.8"),
]
__all__ = ["served_client"]
CONTENT = '{"messages":["the arguments of a call"]}'


class Run:
    """A claimed run with two checkpoint revisions."""

    def __init__(self, client: Any) -> None:
        self.client, stem = client, uuid.uuid4().hex
        self.context = "context-" + stem
        self.run = _admit_run(client, stem, self.context)
        note = _store_memory_document(client, "notes/" + stem, "a note")
        self.digest = hashlib.sha256(CONTENT.encode()).hexdigest()
        for expected in (None, 1):
            client.work_items.publish_checkpoint(
                **self.names,
                context_id=self.context,
                **self.fence,
                expected_revision=expected,
                snapshot={
                    "content": CONTENT,
                    "payload_digest": self.digest,
                    "short_term": [note],
                    "long_term": [note],
                },
                idempotency_key=f"publish-{stem}-{expected}",
            )

    @property
    def names(self) -> dict[str, Any]:
        named = {name: self.run[name] for name in ("work_item_id", "run_id")}
        return {"tenant": TEST_TENANT, **named}

    @property
    def fence(self) -> dict[str, Any]:
        return {n: self.run[n] for n in ("worker_id", "lease_epoch", "fencing_token")}

    def read(self) -> dict[str, Any]:
        found = self.client.work_items.get_checkpoint(
            **self.names, context_id=self.context
        )
        assert found is not None
        assert (found["revision"], found["payload_digest"]) == (2, self.digest)
        assert found["written_at_ms"] > 0
        return found

    def end(self, outcome: str) -> None:
        more = {"error_ref": "error:none"} if outcome == "failed" else {}
        self.client.work_items.commit_result(
            tenant=TEST_TENANT,
            work_item_id=self.run["work_item_id"],
            **self.fence,
            idempotency_key=f"commit-{uuid.uuid4().hex}",
            outcome=outcome,
            now_ms=int(time.time() * 1000),
            **more,
        )

    def delete(self) -> int:
        return self.client.work_items.delete_checkpoints(
            **self.names, idempotency_key=f"delete-{uuid.uuid4().hex}"
        )["deleted"]


def is_gone(read: dict[str, Any]) -> bool:
    kept = [read["content"], read["short_term"], read["long_term"]]
    assert (read["state"] == "deleted") == (kept == ["", [], []])
    return read["state"] == "deleted"


def test_a_run_that_succeeded_keeps_no_content(served_client: Any) -> None:
    run = Run(served_client)
    assert not is_gone(run.read())
    run.end("succeeded")
    assert is_gone(run.read())
    assert run.delete() == 0


def test_a_failed_run_keeps_it_until_the_owner_deletes_it(served_client: Any) -> None:
    run = Run(served_client)
    with pytest.raises(EngineResponseError, match="WORK_ITEM_NOT_TERMINAL"):
        run.delete()
    run.end("failed")
    assert not is_gone(run.read())
    assert run.delete() == 2
    assert is_gone(run.read())
    assert run.delete() == 0


def test_a_run_nobody_made_is_refused_by_policy(served_client: Any) -> None:
    with pytest.raises(EngineResponseError, match="POLICY_DENIED"):
        served_client.work_items.delete_checkpoints(
            tenant=TEST_TENANT,
            work_item_id=f"work-item:{uuid.uuid4().hex}",
            run_id=uuid.uuid4().hex,
            idempotency_key=uuid.uuid4().hex,
        )
