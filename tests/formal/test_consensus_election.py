# spec: MEDULLA-DURABLE-KERNEL-R881.1
"""Bound test for election safety (MEDULLA-DURABLE-KERNEL-R881.1).

The row's test-spec contract, verbatim: "the theorem checks against the
current model content; a planted two-leader trace is rejected with
`FORMAL_CHECK_FAILED`."

What is bound here:

* the R001.3 content-hash binding: the registry record for the row names the
  pinned toolchain, the current content hash of the consensus model, and the
  VERIFIED verdict; a stale record reports `FORMAL_PROOF_STALE`;
* the theorem check: `dk_election_safety` (the row's formal theorem
  `dk/election_safety`) checks against the current model content — the
  models build under the pinned toolchain and the driver applying the
  theorem to every replayable trace compiles;
* the planted refusal: the planted two-leader trace (n2 wins term 1, then n1
  claims the same term) is refused by the model's replay — the driver
  claiming its admission does not compile, which is the row's
  `FORMAL_CHECK_FAILED`.
"""

from __future__ import annotations

from pathlib import Path

import durable_kernel_formal as fb
import pytest

ROW = "MEDULLA-DURABLE-KERNEL-R881.1"
THEOREM = "dk_election_safety"

POSITIVE_DRIVER = """\
import models.durable_kernel_trace

open Medulla.DurableKernel.Trace
open Medulla.DurableKernel.Consensus

/-- The row's theorem, applied to every replayable trace: a cluster never
has two leaders in the same term. -/
theorem row_theorem_on_every_replayed_trace (tr : List TraceEvent)
    {c : Cluster} (h : replayTrace tr = some c) :
    ∀ n m t, (c.nodes n).leader = some t → (c.nodes m).leader = some t →
      n = m :=
  trace_validates_election_safety tr h

/-- The recorded election trace replays through the step relation. -/
example : (replayTrace electionTrace).isSome = true := by rfl
"""

PLANTED_DRIVER = """\
import models.durable_kernel_trace

open Medulla.DurableKernel.Trace

/-- The planted two-leader trace claims admission. The model refuses it: the
second same-term claim has no majority, so the replay answers `none` and
this driver does not compile. -/
example : (replayTrace twoLeadersTrace).isSome = true := by rfl
"""

pytestmark = [
    pytest.mark.spec(ROW),
    pytest.mark.no_engine,
]


def test_two_leaders_per_term_is_impossible(tmp_path: Path) -> None:
    record = fb.registry_record(ROW)
    fb.require_verified(record, THEOREM, POSITIVE_DRIVER, tmp_path)
    fb.require_refused(record, THEOREM, PLANTED_DRIVER, tmp_path)
