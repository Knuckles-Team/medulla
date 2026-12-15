# spec: MEDULLA-DURABLE-KERNEL-R881.7
"""Bound test for version-checked writer serializability
(MEDULLA-DURABLE-KERNEL-R881.7).

The row's test-spec contract, verbatim: "the theorem checks against the
current model content; a planted non-serializable commit order is rejected
with `FORMAL_CHECK_FAILED`."

What is bound here:

* the R001.3 content-hash binding for the writers model;
* the theorem check:
  `dk_version_checked_writers_are_serializable` (the row's formal theorem
  `dk/version_checked_writers_are_serializable`) checks against the current
  model content — the driver applying the theorem to every replayable writer
  trace compiles under the pin;
* the planted refusal: the planted non-serializable commit order (two
  writers commit against the same observed version 0) is refused by the
  model — the second commit is stale, the version moved with the first
  commit, and the commit rule refuses it, so last-write-wins never happens
  silently.
"""

from __future__ import annotations

from pathlib import Path

import durable_kernel_formal as fb
import pytest

ROW = "MEDULLA-DURABLE-KERNEL-R881.7"
THEOREM = "dk_version_checked_writers_are_serializable"

POSITIVE_DRIVER = """\
import models.durable_kernel_trace

open Medulla.DurableKernel.Trace
open Medulla.DurableKernel.Writes

/-- The row's theorem, applied to every replayable trace: the commits of
version-checked concurrent writers are serializable — the serial order is
the ledger order, consistent with every writer's stated version. -/
theorem row_theorem_on_every_replayed_trace (v0 : Nat)
    (content0 : Writer → Payload) (tr : List WriteEvent) {s : WState}
    (h : replayWTrace v0 content0 tr = some s) :
    s.version = s.v0 + s.committed.length ∧
      ∀ i r, s.committed[i]? = some r → r.expected = s.v0 + i :=
  trace_validates_serializability v0 content0 tr h

/-- The legal writer trace (two version-checked commits, each stating the
version the previous commit advanced to) replays through the step relation. -/
example : (replayWTrace 0 wContent0 wSerialTrace).isSome = true := by rfl
"""

PLANTED_DRIVER = """\
import models.durable_kernel_trace

open Medulla.DurableKernel.Trace

/-- The planted non-serializable commit order claims admission: two writers
commit against the same observed version. The model refuses it — the second
commit is stale, so the replay answers `none` and the claim is refuted. -/
example : replayWClaim 0 wContent0 wNonSerialTrace (wNonSerialClaim 0) = true :=
  by rfl
"""

pytestmark = [
    pytest.mark.spec(ROW),
    pytest.mark.no_engine,
]


def test_commits_are_serializable(tmp_path: Path) -> None:
    record = fb.registry_record(ROW)
    fb.require_verified(record, THEOREM, POSITIVE_DRIVER, tmp_path)
    fb.require_refused(record, THEOREM, PLANTED_DRIVER, tmp_path)
