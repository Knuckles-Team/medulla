# spec: MEDULLA-DURABLE-KERNEL-R881.6
"""Bound test for cross-shard atomic commit
(MEDULLA-DURABLE-KERNEL-R881.6).

The row's test-spec contract, verbatim: "the theorem checks against the
current model content; a planted half-commit is rejected with
`FORMAL_CHECK_FAILED`."

What is bound here:

* the R001.3 content-hash binding for the commit model;
* the theorem check: `dk_cross_shard_atomic_commit` (the row's formal
  theorem `dk/cross_shard_atomic_commit`) checks against the current model
  content — the driver applying the theorem to every replayable cross-shard
  trace compiles under the pin;
* the planted refusal: the planted half-commit (the full
  prepare–decide–apply sequence under a NO environment, with the claim that
  one writing shard holds the commit and another does not) is refuted by the
  model — the replayed end state is the ABORT state and no shard holds the
  commit, so the driver claiming the half-commit does not compile.
"""

from __future__ import annotations

from pathlib import Path

import durable_kernel_formal as fb
import pytest

ROW = "MEDULLA-DURABLE-KERNEL-R881.6"
THEOREM = "dk_cross_shard_atomic_commit"

POSITIVE_DRIVER = """\
import models.durable_kernel_trace

open Medulla.DurableKernel.Trace
open Medulla.DurableKernel.Commit

/-- The row's theorem, applied to every replayable trace: a cross-shard
transaction commits on every writing shard or on none. -/
theorem row_theorem_on_every_replayed_trace (env : Participant → Bool)
    (tr : List CrossShardEvent) {s : XState}
    (h : replayXTrace env tr = some s) :
    (∀ p : Participant, s.applied p = true) ∨
      (∀ p : Participant, s.applied p = false) :=
  trace_validates_atomic_commit env tr h

/-- The legal cross-shard trace (three prepares, the decision, the apply)
replays through the step relation under a YES environment. -/
example : (replayXTrace xAllYesEnv xCommitTrace).isSome = true := by rfl
"""

PLANTED_DRIVER = """\
import models.durable_kernel_trace

open Medulla.DurableKernel.Trace

/-- The planted half-commit claims admission: one writing shard holds the
commit, another does not. The model refutes it — the replayed end state is
the ABORT state, so this driver does not compile. -/
example : replayXClaim xAllNoEnv xHalfCommitTrace xHalfCommitClaim = true := by
  rfl
"""

pytestmark = [
    pytest.mark.spec(ROW),
    pytest.mark.no_engine,
]


def test_commit_is_all_or_none(tmp_path: Path) -> None:
    record = fb.registry_record(ROW)
    fb.require_verified(record, THEOREM, POSITIVE_DRIVER, tmp_path)
    fb.require_refused(record, THEOREM, PLANTED_DRIVER, tmp_path)
