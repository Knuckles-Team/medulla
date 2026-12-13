# spec: MEDULLA-DURABLE-KERNEL-R881.2
"""Bound test for log matching (MEDULLA-DURABLE-KERNEL-R881.2).

The row's test-spec contract, verbatim: "the theorem checks against the
current model content; a planted divergent log is rejected with
`FORMAL_CHECK_FAILED`."

What is bound here:

* the R001.3 content-hash binding for the consensus model;
* the theorem check: `dk_log_matching` (the row's formal theorem
  `dk/log_matching`) checks against the current model content — the driver
  applying the theorem to every replayable trace compiles under the pin;
* the planted refusal: the planted divergent-log trace (the leader appends
  and replicates, then a follower tries to append its own entry) is refused
  by the model's replay — a non-leader cannot append, so the logs cannot
  diverge through the step relation.
"""

from __future__ import annotations

from pathlib import Path

import durable_kernel_formal as fb
import pytest

ROW = "MEDULLA-DURABLE-KERNEL-R881.2"
THEOREM = "dk_log_matching"

POSITIVE_DRIVER = """\
import models.durable_kernel_trace

open Medulla.DurableKernel.Trace
open Medulla.DurableKernel.Consensus

/-- The row's theorem, applied to every replayable trace: two nodes
believing themselves leader of the same term are the same node, and their
logs agree up to the commit index. -/
theorem row_theorem_on_every_replayed_trace (tr : List TraceEvent)
    {c : Cluster} (h : replayTrace tr = some c) (n m : Node) (t : Nat)
    (hn : (c.nodes n).leader = some t) (hm : (c.nodes m).leader = some t) :
    n = m ∧
      (c.nodes n).log.take
        (min (c.nodes n).commitIndex (c.nodes m).commitIndex) =
        (c.nodes m).log.take
          (min (c.nodes n).commitIndex (c.nodes m).commitIndex) :=
  trace_validates_log_matching tr h n m t hn hm

/-- The recorded commit trace (election, append, replication, ack) replays
through the step relation. -/
example : (replayTrace committedTrace).isSome = true := by rfl
"""

PLANTED_DRIVER = """\
import models.durable_kernel_trace

open Medulla.DurableKernel.Trace

/-- The planted divergent-log trace claims admission. The model refuses it:
a non-leader cannot append, so the replay answers `none`. -/
example : (replayTrace divergentLogTrace).isSome = true := by rfl
"""

pytestmark = [
    pytest.mark.spec(ROW),
    pytest.mark.no_engine,
]


def test_log_matching_holds(tmp_path: Path) -> None:
    record = fb.registry_record(ROW)
    fb.require_verified(record, THEOREM, POSITIVE_DRIVER, tmp_path)
    fb.require_refused(record, THEOREM, PLANTED_DRIVER, tmp_path)
