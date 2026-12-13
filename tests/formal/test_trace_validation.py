# spec: MEDULLA-FORMAL-VERIFICATION-R001.4
"""Bound test for trace validation
(MEDULLA-FORMAL-VERIFICATION-R001.4).

The row's test-spec contract, verbatim: "it replays a recorded consensus
trace against the compiled model and asserts admission; a planted illegal
event sequence is rejected with `FORMAL_TRACE_REJECTED`."

What is bound here:

* the R001.3 content-hash binding for the trace model;
* a recorded consensus trace replays against the compiled model and is
  admitted: every event is an event the model admits (the replay folds the
  rules over the events) and the trace ends in a model-admitted state (the
  end state satisfies the inductive invariant);
* a planted illegal event sequence (the two-leader trace) is rejected: the
  driver claiming its admission does not compile, which is the row's
  `FORMAL_TRACE_REJECTED`.
"""

from __future__ import annotations

from pathlib import Path

import durable_kernel_formal as fb
import pytest

ROW = "MEDULLA-FORMAL-VERIFICATION-R001.4"
THEOREM = "replayTrace_stepStar"

ADMITTED_DRIVER = """\
import models.durable_kernel_trace

open Medulla.DurableKernel.Trace
open Medulla.DurableKernel.Consensus

/-- The recorded trace validates: every event is an event the model admits
(the replay folds the rules over the events without getting stuck), and the
trace ends in a model-admitted state. -/
example : (replayTrace committedTrace).isSome = true := by rfl

/-- The end state of every replayable trace satisfies the inductive
invariant — the model-admitted state. -/
theorem trace_ends_in_an_admitted_state (tr : List TraceEvent)
    {c : Cluster} (h : replayTrace tr = some c) : Inv c :=
  replayTrace_inv tr h
"""

PLANTED_DRIVER = """\
import models.durable_kernel_trace

open Medulla.DurableKernel.Trace

/-- The planted illegal event sequence claims admission. The model rejects
it: the two-leader trace has no majority for the second same-term claim,
so the replay answers `none` and this driver does not compile. -/
example : (replayTrace twoLeadersTrace).isSome = true := by rfl
"""

pytestmark = [
    pytest.mark.spec(ROW),
    pytest.mark.no_engine,
]


def test_recorded_trace_validates(tmp_path: Path) -> None:
    record = fb.registry_record(ROW)
    fb.binding(record, THEOREM)
    fb.build_models()

    admitted = fb.compile_driver("admitted", ADMITTED_DRIVER, tmp_path)
    if admitted.returncode != 0:
        raise AssertionError(
            f"{fb.FORMAL_TRACE_REJECTED}: the recorded trace did not validate:\n"
            f"{admitted.stdout}\n{admitted.stderr}"
        )

    planted = fb.compile_driver("planted", PLANTED_DRIVER, tmp_path)
    if planted.returncode == 0:
        raise AssertionError(
            f"{fb.FORMAL_TRACE_REJECTED}: the planted illegal event sequence "
            f"was NOT rejected — the driver compiled"
        )
