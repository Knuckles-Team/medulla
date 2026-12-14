"""MEDULLA-DECISION-ENGINE-R134.111.13 client mirror of the task-plan input digest.

L1, no engine: the client recomputes ``eg/task-plan-input/v1`` over a proposal
whose call arguments are NOT in sorted key order. The engine builds
``serde_json`` with ``preserve_order``, so it digests the keys in the order the
caller sent them; the client must hash those same bytes, not a sorted copy.
"""

import hashlib

import pytest

from medulla import decision_client as dc

pytestmark = pytest.mark.no_engine


def _proposal() -> dict:
    return {
        "tasks": [
            {
                "task_id": "join",
                "prompt": "Joined",
                "depends_on": [],
                "call": {
                    "server": "github",
                    "tool": "create_issue",
                    # Deliberately unsorted at both levels.
                    "arguments": {
                        "title": "Joined",
                        "body": {"$ref": "steps.c.output.summary", "alt": 1},
                    },
                },
            }
        ],
        "output_task_id": "join",
        "max_concurrency": 1,
        "max_steps": 1,
    }


# spec: MEDULLA-DECISION-ENGINE-R134.111.13
@pytest.mark.spec("MEDULLA-DECISION-ENGINE-R134.111.13")
def test_the_input_digest_hashes_call_arguments_in_the_order_sent() -> None:
    body = dc._task_plan_body(_proposal())
    wire = (
        '{"tasks":[{"task_id":"join","prompt":"Joined","depends_on":[],'
        '"call":{"server":"github","tool":"create_issue","arguments":'
        '{"title":"Joined","body":{"$ref":"steps.c.output.summary","alt":1}}}}],'
        '"output_task_id":"join","max_concurrency":1,"max_steps":1}'
    )
    expected = hashlib.sha256(b"eg/task-plan-input/v1\x00" + wire.encode()).hexdigest()
    from medulla.decision._digest import digest_text

    assert digest_text("eg/task-plan-input/v1", body) == "sha256:" + expected
