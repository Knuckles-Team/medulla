# spec: MEDULLA-DURABLE-KERNEL-R881.5
"""Bound test for membership-change safety
(MEDULLA-DURABLE-KERNEL-R881.5).

The row's test-spec contract, verbatim: "the theorem checks against the
current model content; a planted unsafe change is rejected with
`FORMAL_CHECK_FAILED`."

What is bound here:

* the R001.3 content-hash binding for the consensus model;
* the theorem check: `dk_membership_change_preserves_safety` (the row's
  formal theorem `dk/membership_change_preserves_safety`) checks against the
  current model content — the driver applying the theorem to every
  replayable trace compiles under the pin;
* the planted refusal: the planted unsafe-change trace (the shrink machine
  jumps straight to `completed` — `complete` is admitted only from
  `removalCommitted`) is refused by the model's replay.
"""

from __future__ import annotations

from pathlib import Path

import durable_kernel_formal as fb
import pytest

ROW = "MEDULLA-DURABLE-KERNEL-R881.5"
THEOREM = "dk_membership_change_preserves_safety"

POSITIVE_DRIVER = """\
import models.durable_kernel_trace

open Medulla.DurableKernel.Trace
open Medulla.DurableKernel.Consensus

/-- The row's theorem, applied to every replayable trace: a membership
change neither produces two leaders nor loses a committed entry. -/
theorem row_theorem_on_every_replayed_change (tr : List TraceEvent)
    {c d : Cluster} (h : replayTrace tr = some c) (hcd : StepStar c d) :
    (∀ n m t, (d.nodes n).leader = some t → (d.nodes m).leader = some t →
        n = m) ∧
      c.acked = d.acked.take c.acked.length :=
  trace_validates_membership_change tr h hcd

/-- The recorded membership trace (the shrink machine walking the removal
from `proposed` to `safetyChecked`) replays through the step relation. -/
example : (replayTrace shrinkTrace).isSome = true := by rfl
"""

PLANTED_DRIVER = """\
import models.durable_kernel_trace

open Medulla.DurableKernel.Trace

/-- The planted unsafe-change trace claims admission. The model refuses it:
`complete` is admitted only from `removalCommitted`, so the replay answers
`none`. -/
example : (replayTrace unsafeShrinkTrace).isSome = true := by rfl
"""

pytestmark = [
    pytest.mark.spec(ROW),
    pytest.mark.no_engine,
]


def test_membership_change_preserves_safety(tmp_path: Path) -> None:
    record = fb.registry_record(ROW)
    fb.require_verified(record, THEOREM, POSITIVE_DRIVER, tmp_path)
    fb.require_refused(record, THEOREM, PLANTED_DRIVER, tmp_path)
