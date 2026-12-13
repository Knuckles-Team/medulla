# spec: MEDULLA-DURABLE-KERNEL-R881.3
"""Bound test for leader completeness (MEDULLA-DURABLE-KERNEL-R881.3).

The row's test-spec contract, verbatim: "the theorem checks against the
current model content; a planted lost commit is rejected with
`FORMAL_CHECK_FAILED`."

What is bound here:

* the R001.3 content-hash binding for the consensus model;
* the theorem check: `dk_leader_completeness` (the row's formal theorem
  `dk/leader_completeness`) checks against the current model content — the
  driver applying the committed-in-log and no-acknowledged-commit-lost
  theorems to every replayable trace compiles under the pin;
* the planted refusal: the planted lost-commit trace (the leader
  acknowledges index 1 before the entry is in its log) is refused by the
  model's replay — the commit rule refuses indices past the log's end
  (commit-before-acknowledged, one-fsync durability).
"""

from __future__ import annotations

from pathlib import Path

import durable_kernel_formal as fb
import pytest

ROW = "MEDULLA-DURABLE-KERNEL-R881.3"
THEOREM = "dk_leader_completeness"

POSITIVE_DRIVER = """\
import models.durable_kernel_trace

open Medulla.DurableKernel.Trace
open Medulla.DurableKernel.Consensus

/-- Every committed entry is in the leader's log: the committed prefix is
the acknowledged prefix, on every replayable trace. -/
theorem row_theorem_committed_in_log (tr : List TraceEvent) {c : Cluster}
    (h : replayTrace tr = some c) (n : Node) :
    (c.nodes n).log.take (c.nodes n).commitIndex =
      c.acked.take (c.nodes n).commitIndex :=
  trace_validates_committed_in_log tr h n

/-- No acknowledged commit is ever lost along any step chain — elections
included. -/
theorem row_theorem_no_acknowledged_commit_lost (tr : List TraceEvent)
    {c d : Cluster} (h : replayTrace tr = some c) (hcd : StepStar c d) :
    c.acked = d.acked.take c.acked.length :=
  trace_validates_leader_completeness tr h hcd

/-- The recorded commit trace replays through the step relation. -/
example : (replayTrace committedTrace).isSome = true := by rfl
"""

PLANTED_DRIVER = """\
import models.durable_kernel_trace

open Medulla.DurableKernel.Trace

/-- The planted lost-commit trace claims admission. The model refuses it:
the entry is not in the leader's log, so the replay answers `none`. -/
example : (replayTrace lostCommitTrace).isSome = true := by rfl
"""

pytestmark = [
    pytest.mark.spec(ROW),
    pytest.mark.no_engine,
]


def test_committed_entries_survive_election(tmp_path: Path) -> None:
    record = fb.registry_record(ROW)
    fb.require_verified(record, THEOREM, POSITIVE_DRIVER, tmp_path)
    fb.require_refused(record, THEOREM, PLANTED_DRIVER, tmp_path)
