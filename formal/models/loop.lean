import models.Shared

/-!
 GENERATED FILE - DO NOT EDIT.

 One Lean model per explicit state machine declared through
 medulla-statechart (MEDULLA-FORMAL-VERIFICATION-R001.8). Emitted by
 `scripts/export_statecharts.py`; the drift gate (`--check`) regenerates
 from the current Rust and compares content hashes against
 `formal/models/manifest.json`.

 Every machine lives in its own namespace (`Formal.Machine.<machine>`):
 the derived `DecidableEq`/`BEq`/`Repr` instances of the machine's
 `State`/`Event` would otherwise collide across modules (the auto-generated
 instance names are global), and the root module imports every machine.
-/

namespace Formal.Machine.loop

open Formal

inductive State where
  | submitted
  | running
  | pending
  | validating
  | paused
  | orphaned
  | completed
  | failed
  | cancelled
  | rejected
  | max_iterations_exceeded
  | budget_exceeded
  | wall_clock_exceeded
  | stalled
  | error_threshold_exceeded
  | external_event_satisfied

deriving instance DecidableEq, BEq, Repr for State

inductive Event where
  | claim
  | pretick
  | resume
  | posttick
  | reject
  | lease_lost

deriving instance DecidableEq, BEq, Repr for Event

def states : List State := [.submitted, .running, .pending, .validating, .paused, .orphaned, .completed, .failed, .cancelled, .rejected, .max_iterations_exceeded, .budget_exceeded, .wall_clock_exceeded, .stalled, .error_threshold_exceeded, .external_event_satisfied]

def alphabet : List Event := [.claim, .pretick, .resume, .posttick, .reject, .lease_lost]

def initial : State := .submitted

def finals : List State := [.completed, .failed, .cancelled, .rejected, .max_iterations_exceeded, .budget_exceeded, .wall_clock_exceeded, .stalled, .error_threshold_exceeded, .external_event_satisfied]

def transitions : List (TransitionRec State Event) :=
[
  { src := .submitted, event := .claim, dst := .running, guard := some (.always), label := none }
, { src := .orphaned, event := .claim, dst := .running, guard := some (.always), label := none }
, { src := .submitted, event := .reject, dst := .rejected, guard := some (.always), label := none }
, { src := .running, event := .pretick, dst := .paused, guard := some (.eventEq "human_signal" (.string "pause")), label := none }
, { src := .pending, event := .pretick, dst := .paused, guard := some (.eventEq "human_signal" (.string "pause")), label := none }
, { src := .validating, event := .pretick, dst := .paused, guard := some (.eventEq "human_signal" (.string "pause")), label := none }
, { src := .running, event := .pretick, dst := .cancelled, guard := some (.disjunction (.eventEq "human_signal" (.string "kill")) (.disjunction (.eventEq "human_signal" (.string "cancel")) (.eventEq "human_signal" (.string "stop")))), label := none }
, { src := .pending, event := .pretick, dst := .cancelled, guard := some (.disjunction (.eventEq "human_signal" (.string "kill")) (.disjunction (.eventEq "human_signal" (.string "cancel")) (.eventEq "human_signal" (.string "stop")))), label := none }
, { src := .validating, event := .pretick, dst := .cancelled, guard := some (.disjunction (.eventEq "human_signal" (.string "kill")) (.disjunction (.eventEq "human_signal" (.string "cancel")) (.eventEq "human_signal" (.string "stop")))), label := none }
, { src := .running, event := .pretick, dst := .budget_exceeded, guard := some (.eventEq "budget_exceeded" (.bool true)), label := none }
, { src := .pending, event := .pretick, dst := .budget_exceeded, guard := some (.eventEq "budget_exceeded" (.bool true)), label := none }
, { src := .validating, event := .pretick, dst := .budget_exceeded, guard := some (.eventEq "budget_exceeded" (.bool true)), label := none }
, { src := .running, event := .pretick, dst := .external_event_satisfied, guard := some (.eventEq "external_event_fired" (.bool true)), label := none }
, { src := .pending, event := .pretick, dst := .external_event_satisfied, guard := some (.eventEq "external_event_fired" (.bool true)), label := none }
, { src := .validating, event := .pretick, dst := .external_event_satisfied, guard := some (.eventEq "external_event_fired" (.bool true)), label := none }
, { src := .paused, event := .resume, dst := .running, guard := some (.always), label := none }
, { src := .running, event := .posttick, dst := .completed, guard := some (.eventEq "measured_pass" (.bool true)), label := none }
, { src := .pending, event := .posttick, dst := .completed, guard := some (.eventEq "measured_pass" (.bool true)), label := none }
, { src := .validating, event := .posttick, dst := .completed, guard := some (.eventEq "measured_pass" (.bool true)), label := none }
, { src := .running, event := .posttick, dst := .error_threshold_exceeded, guard := some (.conjunction (.eventEq "retryable_failure" (.bool true)) (.eventEq "error_threshold_tripped" (.bool true))), label := none }
, { src := .pending, event := .posttick, dst := .error_threshold_exceeded, guard := some (.conjunction (.eventEq "retryable_failure" (.bool true)) (.eventEq "error_threshold_tripped" (.bool true))), label := none }
, { src := .validating, event := .posttick, dst := .error_threshold_exceeded, guard := some (.conjunction (.eventEq "retryable_failure" (.bool true)) (.eventEq "error_threshold_tripped" (.bool true))), label := none }
, { src := .running, event := .posttick, dst := .stalled, guard := some (.eventEq "stalled" (.bool true)), label := none }
, { src := .pending, event := .posttick, dst := .stalled, guard := some (.eventEq "stalled" (.bool true)), label := none }
, { src := .validating, event := .posttick, dst := .stalled, guard := some (.eventEq "stalled" (.bool true)), label := none }
, { src := .running, event := .posttick, dst := .running, guard := some (.eventEq "retryable_failure" (.bool true)), label := none }
, { src := .pending, event := .posttick, dst := .pending, guard := some (.eventEq "retryable_failure" (.bool true)), label := none }
, { src := .validating, event := .posttick, dst := .validating, guard := some (.eventEq "retryable_failure" (.bool true)), label := none }
, { src := .running, event := .posttick, dst := .completed, guard := some (.eventEq "callee_terminal" (.string "completed")), label := none }
, { src := .pending, event := .posttick, dst := .completed, guard := some (.eventEq "callee_terminal" (.string "completed")), label := none }
, { src := .validating, event := .posttick, dst := .completed, guard := some (.eventEq "callee_terminal" (.string "completed")), label := none }
, { src := .running, event := .posttick, dst := .failed, guard := some (.eventEq "callee_terminal" (.string "failed")), label := none }
, { src := .running, event := .posttick, dst := .cancelled, guard := some (.eventEq "callee_terminal" (.string "cancelled")), label := none }
, { src := .running, event := .posttick, dst := .rejected, guard := some (.eventEq "callee_terminal" (.string "rejected")), label := none }
, { src := .running, event := .posttick, dst := .max_iterations_exceeded, guard := some (.eventEq "callee_terminal" (.string "max_iterations_exceeded")), label := none }
, { src := .running, event := .posttick, dst := .budget_exceeded, guard := some (.eventEq "callee_terminal" (.string "budget_exceeded")), label := none }
, { src := .running, event := .posttick, dst := .wall_clock_exceeded, guard := some (.eventEq "callee_terminal" (.string "wall_clock_exceeded")), label := none }
, { src := .running, event := .posttick, dst := .stalled, guard := some (.eventEq "callee_terminal" (.string "stalled")), label := none }
, { src := .running, event := .posttick, dst := .error_threshold_exceeded, guard := some (.eventEq "callee_terminal" (.string "error_threshold_exceeded")), label := none }
, { src := .running, event := .posttick, dst := .external_event_satisfied, guard := some (.eventEq "callee_terminal" (.string "external_event_satisfied")), label := none }
, { src := .pending, event := .posttick, dst := .failed, guard := some (.eventEq "callee_terminal" (.string "failed")), label := none }
, { src := .pending, event := .posttick, dst := .cancelled, guard := some (.eventEq "callee_terminal" (.string "cancelled")), label := none }
, { src := .pending, event := .posttick, dst := .rejected, guard := some (.eventEq "callee_terminal" (.string "rejected")), label := none }
, { src := .pending, event := .posttick, dst := .max_iterations_exceeded, guard := some (.eventEq "callee_terminal" (.string "max_iterations_exceeded")), label := none }
, { src := .pending, event := .posttick, dst := .budget_exceeded, guard := some (.eventEq "callee_terminal" (.string "budget_exceeded")), label := none }
, { src := .pending, event := .posttick, dst := .wall_clock_exceeded, guard := some (.eventEq "callee_terminal" (.string "wall_clock_exceeded")), label := none }
, { src := .pending, event := .posttick, dst := .stalled, guard := some (.eventEq "callee_terminal" (.string "stalled")), label := none }
, { src := .pending, event := .posttick, dst := .error_threshold_exceeded, guard := some (.eventEq "callee_terminal" (.string "error_threshold_exceeded")), label := none }
, { src := .pending, event := .posttick, dst := .external_event_satisfied, guard := some (.eventEq "callee_terminal" (.string "external_event_satisfied")), label := none }
, { src := .validating, event := .posttick, dst := .failed, guard := some (.eventEq "callee_terminal" (.string "failed")), label := none }
, { src := .validating, event := .posttick, dst := .cancelled, guard := some (.eventEq "callee_terminal" (.string "cancelled")), label := none }
, { src := .validating, event := .posttick, dst := .rejected, guard := some (.eventEq "callee_terminal" (.string "rejected")), label := none }
, { src := .validating, event := .posttick, dst := .max_iterations_exceeded, guard := some (.eventEq "callee_terminal" (.string "max_iterations_exceeded")), label := none }
, { src := .validating, event := .posttick, dst := .budget_exceeded, guard := some (.eventEq "callee_terminal" (.string "budget_exceeded")), label := none }
, { src := .validating, event := .posttick, dst := .wall_clock_exceeded, guard := some (.eventEq "callee_terminal" (.string "wall_clock_exceeded")), label := none }
, { src := .validating, event := .posttick, dst := .stalled, guard := some (.eventEq "callee_terminal" (.string "stalled")), label := none }
, { src := .validating, event := .posttick, dst := .error_threshold_exceeded, guard := some (.eventEq "callee_terminal" (.string "error_threshold_exceeded")), label := none }
, { src := .validating, event := .posttick, dst := .external_event_satisfied, guard := some (.eventEq "callee_terminal" (.string "external_event_satisfied")), label := none }
, { src := .running, event := .posttick, dst := .max_iterations_exceeded, guard := some (.eventEq "turn_cap_reached" (.bool true)), label := none }
, { src := .pending, event := .posttick, dst := .max_iterations_exceeded, guard := some (.eventEq "turn_cap_reached" (.bool true)), label := none }
, { src := .validating, event := .posttick, dst := .max_iterations_exceeded, guard := some (.eventEq "turn_cap_reached" (.bool true)), label := none }
, { src := .running, event := .posttick, dst := .wall_clock_exceeded, guard := some (.eventEq "deadline_passed" (.bool true)), label := none }
, { src := .pending, event := .posttick, dst := .wall_clock_exceeded, guard := some (.eventEq "deadline_passed" (.bool true)), label := none }
, { src := .validating, event := .posttick, dst := .wall_clock_exceeded, guard := some (.eventEq "deadline_passed" (.bool true)), label := none }
, { src := .running, event := .posttick, dst := .running, guard := some (.eventEq "heartbeat_target" (.string "running")), label := none }
, { src := .running, event := .posttick, dst := .pending, guard := some (.eventEq "heartbeat_target" (.string "pending")), label := none }
, { src := .running, event := .posttick, dst := .validating, guard := some (.eventEq "heartbeat_target" (.string "validating")), label := none }
, { src := .pending, event := .posttick, dst := .running, guard := some (.eventEq "heartbeat_target" (.string "running")), label := none }
, { src := .pending, event := .posttick, dst := .pending, guard := some (.eventEq "heartbeat_target" (.string "pending")), label := none }
, { src := .pending, event := .posttick, dst := .validating, guard := some (.eventEq "heartbeat_target" (.string "validating")), label := none }
, { src := .validating, event := .posttick, dst := .running, guard := some (.eventEq "heartbeat_target" (.string "running")), label := none }
, { src := .validating, event := .posttick, dst := .pending, guard := some (.eventEq "heartbeat_target" (.string "pending")), label := none }
, { src := .validating, event := .posttick, dst := .validating, guard := some (.eventEq "heartbeat_target" (.string "validating")), label := none }
, { src := .running, event := .lease_lost, dst := .orphaned, guard := some (.always), label := none }
, { src := .pending, event := .lease_lost, dst := .orphaned, guard := some (.always), label := none }
, { src := .validating, event := .lease_lost, dst := .orphaned, guard := some (.always), label := none }
  ]

def stepTable : List (State × Event × StepResult State) :=
  states.flatMap fun s => alphabet.map fun e =>
    (s, e, transitionStep transitions s e [])

/-- The coverage matrix of the declared S x Sigma grid (check.rs): every cell
is classified -- the engine's own totality statement, decided. -/
theorem coverage_matrix_is :
    coverageMatrix states alphabet transitions =
[
  (.submitted, .claim, .defined .running true)
, (.submitted, .pretick, .noOp)
, (.submitted, .resume, .noOp)
, (.submitted, .posttick, .noOp)
, (.submitted, .reject, .defined .rejected true)
, (.submitted, .lease_lost, .noOp)
, (.running, .claim, .noOp)
, (.running, .pretick, .definedMany [.paused, .cancelled, .budget_exceeded, .external_event_satisfied])
, (.running, .resume, .noOp)
, (.running, .posttick, .definedMany [.completed, .error_threshold_exceeded, .stalled, .running, .completed, .failed, .cancelled, .rejected, .max_iterations_exceeded, .budget_exceeded, .wall_clock_exceeded, .stalled, .error_threshold_exceeded, .external_event_satisfied, .max_iterations_exceeded, .wall_clock_exceeded, .running, .pending, .validating])
, (.running, .reject, .noOp)
, (.running, .lease_lost, .defined .orphaned true)
, (.pending, .claim, .noOp)
, (.pending, .pretick, .definedMany [.paused, .cancelled, .budget_exceeded, .external_event_satisfied])
, (.pending, .resume, .noOp)
, (.pending, .posttick, .definedMany [.completed, .error_threshold_exceeded, .stalled, .pending, .completed, .failed, .cancelled, .rejected, .max_iterations_exceeded, .budget_exceeded, .wall_clock_exceeded, .stalled, .error_threshold_exceeded, .external_event_satisfied, .max_iterations_exceeded, .wall_clock_exceeded, .running, .pending, .validating])
, (.pending, .reject, .noOp)
, (.pending, .lease_lost, .defined .orphaned true)
, (.validating, .claim, .noOp)
, (.validating, .pretick, .definedMany [.paused, .cancelled, .budget_exceeded, .external_event_satisfied])
, (.validating, .resume, .noOp)
, (.validating, .posttick, .definedMany [.completed, .error_threshold_exceeded, .stalled, .validating, .completed, .failed, .cancelled, .rejected, .max_iterations_exceeded, .budget_exceeded, .wall_clock_exceeded, .stalled, .error_threshold_exceeded, .external_event_satisfied, .max_iterations_exceeded, .wall_clock_exceeded, .running, .pending, .validating])
, (.validating, .reject, .noOp)
, (.validating, .lease_lost, .defined .orphaned true)
, (.paused, .claim, .noOp)
, (.paused, .pretick, .noOp)
, (.paused, .resume, .defined .running true)
, (.paused, .posttick, .noOp)
, (.paused, .reject, .noOp)
, (.paused, .lease_lost, .noOp)
, (.orphaned, .claim, .defined .running true)
, (.orphaned, .pretick, .noOp)
, (.orphaned, .resume, .noOp)
, (.orphaned, .posttick, .noOp)
, (.orphaned, .reject, .noOp)
, (.orphaned, .lease_lost, .noOp)
, (.completed, .claim, .noOp)
, (.completed, .pretick, .noOp)
, (.completed, .resume, .noOp)
, (.completed, .posttick, .noOp)
, (.completed, .reject, .noOp)
, (.completed, .lease_lost, .noOp)
, (.failed, .claim, .noOp)
, (.failed, .pretick, .noOp)
, (.failed, .resume, .noOp)
, (.failed, .posttick, .noOp)
, (.failed, .reject, .noOp)
, (.failed, .lease_lost, .noOp)
, (.cancelled, .claim, .noOp)
, (.cancelled, .pretick, .noOp)
, (.cancelled, .resume, .noOp)
, (.cancelled, .posttick, .noOp)
, (.cancelled, .reject, .noOp)
, (.cancelled, .lease_lost, .noOp)
, (.rejected, .claim, .noOp)
, (.rejected, .pretick, .noOp)
, (.rejected, .resume, .noOp)
, (.rejected, .posttick, .noOp)
, (.rejected, .reject, .noOp)
, (.rejected, .lease_lost, .noOp)
, (.max_iterations_exceeded, .claim, .noOp)
, (.max_iterations_exceeded, .pretick, .noOp)
, (.max_iterations_exceeded, .resume, .noOp)
, (.max_iterations_exceeded, .posttick, .noOp)
, (.max_iterations_exceeded, .reject, .noOp)
, (.max_iterations_exceeded, .lease_lost, .noOp)
, (.budget_exceeded, .claim, .noOp)
, (.budget_exceeded, .pretick, .noOp)
, (.budget_exceeded, .resume, .noOp)
, (.budget_exceeded, .posttick, .noOp)
, (.budget_exceeded, .reject, .noOp)
, (.budget_exceeded, .lease_lost, .noOp)
, (.wall_clock_exceeded, .claim, .noOp)
, (.wall_clock_exceeded, .pretick, .noOp)
, (.wall_clock_exceeded, .resume, .noOp)
, (.wall_clock_exceeded, .posttick, .noOp)
, (.wall_clock_exceeded, .reject, .noOp)
, (.wall_clock_exceeded, .lease_lost, .noOp)
, (.stalled, .claim, .noOp)
, (.stalled, .pretick, .noOp)
, (.stalled, .resume, .noOp)
, (.stalled, .posttick, .noOp)
, (.stalled, .reject, .noOp)
, (.stalled, .lease_lost, .noOp)
, (.error_threshold_exceeded, .claim, .noOp)
, (.error_threshold_exceeded, .pretick, .noOp)
, (.error_threshold_exceeded, .resume, .noOp)
, (.error_threshold_exceeded, .posttick, .noOp)
, (.error_threshold_exceeded, .reject, .noOp)
, (.error_threshold_exceeded, .lease_lost, .noOp)
, (.external_event_satisfied, .claim, .noOp)
, (.external_event_satisfied, .pretick, .noOp)
, (.external_event_satisfied, .resume, .noOp)
, (.external_event_satisfied, .posttick, .noOp)
, (.external_event_satisfied, .reject, .noOp)
, (.external_event_satisfied, .lease_lost, .noOp)
  ] := by decide

/-- The transition relation sampled on the empty payload: what the machine
does on every declared (state, event) cell when no signal field is sent. -/
theorem step_table_is : stepTable =
[
  (.submitted, .claim, .fired .running none)
, (.submitted, .pretick, .noOp .noTransitionDefined)
, (.submitted, .resume, .noOp .noTransitionDefined)
, (.submitted, .posttick, .noOp .noTransitionDefined)
, (.submitted, .reject, .fired .rejected none)
, (.submitted, .lease_lost, .noOp .noTransitionDefined)
, (.running, .claim, .noOp .noTransitionDefined)
, (.running, .pretick, .noOp .allGuardsFalse)
, (.running, .resume, .noOp .noTransitionDefined)
, (.running, .posttick, .noOp .allGuardsFalse)
, (.running, .reject, .noOp .noTransitionDefined)
, (.running, .lease_lost, .fired .orphaned none)
, (.pending, .claim, .noOp .noTransitionDefined)
, (.pending, .pretick, .noOp .allGuardsFalse)
, (.pending, .resume, .noOp .noTransitionDefined)
, (.pending, .posttick, .noOp .allGuardsFalse)
, (.pending, .reject, .noOp .noTransitionDefined)
, (.pending, .lease_lost, .fired .orphaned none)
, (.validating, .claim, .noOp .noTransitionDefined)
, (.validating, .pretick, .noOp .allGuardsFalse)
, (.validating, .resume, .noOp .noTransitionDefined)
, (.validating, .posttick, .noOp .allGuardsFalse)
, (.validating, .reject, .noOp .noTransitionDefined)
, (.validating, .lease_lost, .fired .orphaned none)
, (.paused, .claim, .noOp .noTransitionDefined)
, (.paused, .pretick, .noOp .noTransitionDefined)
, (.paused, .resume, .fired .running none)
, (.paused, .posttick, .noOp .noTransitionDefined)
, (.paused, .reject, .noOp .noTransitionDefined)
, (.paused, .lease_lost, .noOp .noTransitionDefined)
, (.orphaned, .claim, .fired .running none)
, (.orphaned, .pretick, .noOp .noTransitionDefined)
, (.orphaned, .resume, .noOp .noTransitionDefined)
, (.orphaned, .posttick, .noOp .noTransitionDefined)
, (.orphaned, .reject, .noOp .noTransitionDefined)
, (.orphaned, .lease_lost, .noOp .noTransitionDefined)
, (.completed, .claim, .noOp .noTransitionDefined)
, (.completed, .pretick, .noOp .noTransitionDefined)
, (.completed, .resume, .noOp .noTransitionDefined)
, (.completed, .posttick, .noOp .noTransitionDefined)
, (.completed, .reject, .noOp .noTransitionDefined)
, (.completed, .lease_lost, .noOp .noTransitionDefined)
, (.failed, .claim, .noOp .noTransitionDefined)
, (.failed, .pretick, .noOp .noTransitionDefined)
, (.failed, .resume, .noOp .noTransitionDefined)
, (.failed, .posttick, .noOp .noTransitionDefined)
, (.failed, .reject, .noOp .noTransitionDefined)
, (.failed, .lease_lost, .noOp .noTransitionDefined)
, (.cancelled, .claim, .noOp .noTransitionDefined)
, (.cancelled, .pretick, .noOp .noTransitionDefined)
, (.cancelled, .resume, .noOp .noTransitionDefined)
, (.cancelled, .posttick, .noOp .noTransitionDefined)
, (.cancelled, .reject, .noOp .noTransitionDefined)
, (.cancelled, .lease_lost, .noOp .noTransitionDefined)
, (.rejected, .claim, .noOp .noTransitionDefined)
, (.rejected, .pretick, .noOp .noTransitionDefined)
, (.rejected, .resume, .noOp .noTransitionDefined)
, (.rejected, .posttick, .noOp .noTransitionDefined)
, (.rejected, .reject, .noOp .noTransitionDefined)
, (.rejected, .lease_lost, .noOp .noTransitionDefined)
, (.max_iterations_exceeded, .claim, .noOp .noTransitionDefined)
, (.max_iterations_exceeded, .pretick, .noOp .noTransitionDefined)
, (.max_iterations_exceeded, .resume, .noOp .noTransitionDefined)
, (.max_iterations_exceeded, .posttick, .noOp .noTransitionDefined)
, (.max_iterations_exceeded, .reject, .noOp .noTransitionDefined)
, (.max_iterations_exceeded, .lease_lost, .noOp .noTransitionDefined)
, (.budget_exceeded, .claim, .noOp .noTransitionDefined)
, (.budget_exceeded, .pretick, .noOp .noTransitionDefined)
, (.budget_exceeded, .resume, .noOp .noTransitionDefined)
, (.budget_exceeded, .posttick, .noOp .noTransitionDefined)
, (.budget_exceeded, .reject, .noOp .noTransitionDefined)
, (.budget_exceeded, .lease_lost, .noOp .noTransitionDefined)
, (.wall_clock_exceeded, .claim, .noOp .noTransitionDefined)
, (.wall_clock_exceeded, .pretick, .noOp .noTransitionDefined)
, (.wall_clock_exceeded, .resume, .noOp .noTransitionDefined)
, (.wall_clock_exceeded, .posttick, .noOp .noTransitionDefined)
, (.wall_clock_exceeded, .reject, .noOp .noTransitionDefined)
, (.wall_clock_exceeded, .lease_lost, .noOp .noTransitionDefined)
, (.stalled, .claim, .noOp .noTransitionDefined)
, (.stalled, .pretick, .noOp .noTransitionDefined)
, (.stalled, .resume, .noOp .noTransitionDefined)
, (.stalled, .posttick, .noOp .noTransitionDefined)
, (.stalled, .reject, .noOp .noTransitionDefined)
, (.stalled, .lease_lost, .noOp .noTransitionDefined)
, (.error_threshold_exceeded, .claim, .noOp .noTransitionDefined)
, (.error_threshold_exceeded, .pretick, .noOp .noTransitionDefined)
, (.error_threshold_exceeded, .resume, .noOp .noTransitionDefined)
, (.error_threshold_exceeded, .posttick, .noOp .noTransitionDefined)
, (.error_threshold_exceeded, .reject, .noOp .noTransitionDefined)
, (.error_threshold_exceeded, .lease_lost, .noOp .noTransitionDefined)
, (.external_event_satisfied, .claim, .noOp .noTransitionDefined)
, (.external_event_satisfied, .pretick, .noOp .noTransitionDefined)
, (.external_event_satisfied, .resume, .noOp .noTransitionDefined)
, (.external_event_satisfied, .posttick, .noOp .noTransitionDefined)
, (.external_event_satisfied, .reject, .noOp .noTransitionDefined)
, (.external_event_satisfied, .lease_lost, .noOp .noTransitionDefined)
  ] := by decide

/-- List-level certificate: every declared transition targets a declared
state (the TransitionToUndeclared refusal, decided over the table; at the
type level the inductive `State` encoding makes it structural). -/
theorem targets_declared :
    transitions.all (fun tr => states.contains tr.dst) = true := by decide

/-! ## Reachability invariant + no dead state -/

/-- `submitted` is reachable from the initial state. -/
theorem reach_submitted : Reachable transitions initial .submitted :=
  Reachable.init

/-- `running` is reachable from the initial state. -/
theorem reach_running : Reachable transitions initial .running :=
  Reachable.step Reachable.init (by decide : transitionStep transitions .submitted .claim [] = StepResult.fired .running none)

/-- `pending` is reachable from the initial state. -/
theorem reach_pending : Reachable transitions initial .pending :=
  Reachable.step (
    Reachable.step Reachable.init (by decide : transitionStep transitions .submitted .claim [] = StepResult.fired .running none)
) (by decide : transitionStep transitions .running .posttick [
  ("heartbeat_target", (.string "pending"))
  ] = StepResult.fired .pending none)

/-- `validating` is reachable from the initial state. -/
theorem reach_validating : Reachable transitions initial .validating :=
  Reachable.step (
    Reachable.step Reachable.init (by decide : transitionStep transitions .submitted .claim [] = StepResult.fired .running none)
) (by decide : transitionStep transitions .running .posttick [
  ("heartbeat_target", (.string "validating"))
  ] = StepResult.fired .validating none)

/-- `paused` is reachable from the initial state. -/
theorem reach_paused : Reachable transitions initial .paused :=
  Reachable.step (
    Reachable.step Reachable.init (by decide : transitionStep transitions .submitted .claim [] = StepResult.fired .running none)
) (by decide : transitionStep transitions .running .pretick [
  ("human_signal", (.string "pause"))
  ] = StepResult.fired .paused none)

/-- `orphaned` is reachable from the initial state. -/
theorem reach_orphaned : Reachable transitions initial .orphaned :=
  Reachable.step (
    Reachable.step Reachable.init (by decide : transitionStep transitions .submitted .claim [] = StepResult.fired .running none)
) (by decide : transitionStep transitions .running .lease_lost [] = StepResult.fired .orphaned none)

/-- `completed` is reachable from the initial state. -/
theorem reach_completed : Reachable transitions initial .completed :=
  Reachable.step (
    Reachable.step Reachable.init (by decide : transitionStep transitions .submitted .claim [] = StepResult.fired .running none)
) (by decide : transitionStep transitions .running .posttick [
  ("measured_pass", (.bool true))
  ] = StepResult.fired .completed none)

/-- `failed` is reachable from the initial state. -/
theorem reach_failed : Reachable transitions initial .failed :=
  Reachable.step (
    Reachable.step Reachable.init (by decide : transitionStep transitions .submitted .claim [] = StepResult.fired .running none)
) (by decide : transitionStep transitions .running .posttick [
  ("callee_terminal", (.string "failed"))
  ] = StepResult.fired .failed none)

/-- `cancelled` is reachable from the initial state. -/
theorem reach_cancelled : Reachable transitions initial .cancelled :=
  Reachable.step (
    Reachable.step Reachable.init (by decide : transitionStep transitions .submitted .claim [] = StepResult.fired .running none)
) (by decide : transitionStep transitions .running .pretick [
  ("human_signal", (.string "kill"))
  ] = StepResult.fired .cancelled none)

/-- `rejected` is reachable from the initial state. -/
theorem reach_rejected : Reachable transitions initial .rejected :=
  Reachable.step Reachable.init (by decide : transitionStep transitions .submitted .reject [] = StepResult.fired .rejected none)

/-- `max_iterations_exceeded` is reachable from the initial state. -/
theorem reach_max_iterations_exceeded : Reachable transitions initial .max_iterations_exceeded :=
  Reachable.step (
    Reachable.step Reachable.init (by decide : transitionStep transitions .submitted .claim [] = StepResult.fired .running none)
) (by decide : transitionStep transitions .running .posttick [
  ("callee_terminal", (.string "max_iterations_exceeded"))
  ] = StepResult.fired .max_iterations_exceeded none)

/-- `budget_exceeded` is reachable from the initial state. -/
theorem reach_budget_exceeded : Reachable transitions initial .budget_exceeded :=
  Reachable.step (
    Reachable.step Reachable.init (by decide : transitionStep transitions .submitted .claim [] = StepResult.fired .running none)
) (by decide : transitionStep transitions .running .pretick [
  ("budget_exceeded", (.bool true))
  ] = StepResult.fired .budget_exceeded none)

/-- `wall_clock_exceeded` is reachable from the initial state. -/
theorem reach_wall_clock_exceeded : Reachable transitions initial .wall_clock_exceeded :=
  Reachable.step (
    Reachable.step Reachable.init (by decide : transitionStep transitions .submitted .claim [] = StepResult.fired .running none)
) (by decide : transitionStep transitions .running .posttick [
  ("callee_terminal", (.string "wall_clock_exceeded"))
  ] = StepResult.fired .wall_clock_exceeded none)

/-- `stalled` is reachable from the initial state. -/
theorem reach_stalled : Reachable transitions initial .stalled :=
  Reachable.step (
    Reachable.step Reachable.init (by decide : transitionStep transitions .submitted .claim [] = StepResult.fired .running none)
) (by decide : transitionStep transitions .running .posttick [
  ("stalled", (.bool true))
  ] = StepResult.fired .stalled none)

/-- `error_threshold_exceeded` is reachable from the initial state. -/
theorem reach_error_threshold_exceeded : Reachable transitions initial .error_threshold_exceeded :=
  Reachable.step (
    Reachable.step Reachable.init (by decide : transitionStep transitions .submitted .claim [] = StepResult.fired .running none)
) (by decide : transitionStep transitions .running .posttick [
  ("retryable_failure", (.bool true))
  ,   ("error_threshold_tripped", (.bool true))
  ] = StepResult.fired .error_threshold_exceeded none)

/-- `external_event_satisfied` is reachable from the initial state. -/
theorem reach_external_event_satisfied : Reachable transitions initial .external_event_satisfied :=
  Reachable.step (
    Reachable.step Reachable.init (by decide : transitionStep transitions .submitted .claim [] = StepResult.fired .running none)
) (by decide : transitionStep transitions .running .pretick [
  ("external_event_fired", (.bool true))
  ] = StepResult.fired .external_event_satisfied none)

theorem no_dead_state (s : State) : Reachable transitions initial s := by
  cases s
  exact reach_submitted
  exact reach_running
  exact reach_pending
  exact reach_validating
  exact reach_paused
  exact reach_orphaned
  exact reach_completed
  exact reach_failed
  exact reach_cancelled
  exact reach_rejected
  exact reach_max_iterations_exceeded
  exact reach_budget_exceeded
  exact reach_wall_clock_exceeded
  exact reach_stalled
  exact reach_error_threshold_exceeded
  exact reach_external_event_satisfied

/-- Reachability invariant: the reachable set is closed under firing -- every
state a firing step lands in from a reachable state is itself reachable. -/
theorem reachable_closed {s t : State} {e : Event} {p : Payload}
    {label : Option String}
    (hs : Reachable transitions initial s)
    (hstep : transitionStep transitions s e p = StepResult.fired t label) :
    Reachable transitions initial t :=
  Reachable.step hs hstep

/-! ## Total transitions -/

/-- Total transitions: every (state, event, payload) triple is decided --
a candidate edge fires, or the call is a well-defined no-op (transition.rs
never errors on the declared grid). -/
theorem total_transition (s : State) (e : Event) (p : Payload) :
    (∃ t label, transitionStep transitions s e p = StepResult.fired t label) ∨
      ∃ r, transitionStep transitions s e p = StepResult.noOp r :=
  transition_decided transitions s e p

/-! ## The umbrella theorem of the row -/

/-- `fv/generated_model_matches_the_statechart` (MEDULLA-FORMAL-VERIFICATION-R001.8): the generated model IS the declared
statechart -- the three invariants are proved for the declared table, and
every transition targets a declared state. -/
theorem generated_model_matches_the_statechart :
    (∀ (s : State), Reachable transitions initial s) ∧
      (∀ (s : State) (e : Event) (p : Payload),
        (∃ t label, transitionStep transitions s e p = StepResult.fired t label) ∨
          ∃ r, transitionStep transitions s e p = StepResult.noOp r) ∧
      transitions.all (fun tr => states.contains tr.dst) = true :=
  ⟨no_dead_state, total_transition, targets_declared⟩

end Formal.Machine.loop
