# spec: MEDULLA-DURABLE-KERNEL-R881.4
"""Bound test for state-machine safety (MEDULLA-DURABLE-KERNEL-R881.4).

The row's test-spec contract, verbatim: "the theorem checks against the
current model content; a planted divergent apply is rejected with
`FORMAL_CHECK_FAILED`."

What is bound here:

* the R001.3 content-hash binding for the consensus model;
* the theorem check: `dk_state_machine_safety` (the row's formal theorem
  `dk/state_machine_safety`) checks against the current model content — the
  driver applying the theorem to every replayable trace compiles under the
  pin;
* the planted refusal: the planted divergent-apply trace (apply with nothing
  committed) is refused by the model's replay — apply never runs past the
  commit index.
"""

from __future__ import annotations

from pathlib import Path

import durable_kernel_formal as fb
import pytest

ROW = "MEDULLA-DURABLE-KERNEL-R881.4"
THEOREM = "dk_state_machine_safety"

POSITIVE_DRIVER = """\
import models.durable_kernel_trace

open Medulla.DurableKernel.Trace
open Medulla.DurableKernel.Consensus

/-- The row's theorem, applied to every replayable trace: the applied state
machine is a deterministic function of the committed log. -/
theorem row_theorem_on_every_replayed_trace (tr : List TraceEvent)
    {c : Cluster} (h : replayTrace tr = some c) :
    ∀ n m, (c.nodes n).applyIndex = (c.nodes m).applyIndex →
      (c.nodes n).applied = (c.nodes m).applied :=
  trace_validates_state_machine_safety tr h

/-- The recorded apply trace (commit trace plus the committed entry applied)
replays through the step relation. -/
example : (replayTrace applyTrace).isSome = true := by rfl
"""

PLANTED_DRIVER = """\
import models.durable_kernel_trace

open Medulla.DurableKernel.Trace

/-- The planted divergent-apply trace claims admission. The model refuses
it: apply never runs past the commit index, so the replay answers `none`. -/
example : (replayTrace divergentApplyTrace).isSome = true := by rfl
"""

pytestmark = [
    pytest.mark.spec(ROW),
    pytest.mark.no_engine,
]


def test_state_machine_is_a_function_of_the_log(tmp_path: Path) -> None:
    record = fb.registry_record(ROW)
    fb.require_verified(record, THEOREM, POSITIVE_DRIVER, tmp_path)
    fb.require_refused(record, THEOREM, PLANTED_DRIVER, tmp_path)
