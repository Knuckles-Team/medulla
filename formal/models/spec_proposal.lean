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

namespace Formal.Machine.spec_proposal

open Formal

inductive State where
  | drafted
  | in_review
  | approved
  | rejected
  | in_development
  | delivered

deriving instance DecidableEq, BEq, Repr for State

inductive Event where
  | submit
  | approve
  | reject
  | start
  | deliver

deriving instance DecidableEq, BEq, Repr for Event

def states : List State := [.drafted, .in_review, .approved, .rejected, .in_development, .delivered]

def alphabet : List Event := [.submit, .approve, .reject, .start, .deliver]

def initial : State := .drafted

def finals : List State := [.rejected, .delivered]

def transitions : List (TransitionRec State Event) :=
[
  { src := .drafted, event := .submit, dst := .in_review, guard := some (.always), label := none }
, { src := .in_review, event := .approve, dst := .approved, guard := some (.always), label := none }
, { src := .in_review, event := .reject, dst := .rejected, guard := some (.always), label := none }
, { src := .approved, event := .start, dst := .in_development, guard := some (.always), label := none }
, { src := .in_development, event := .deliver, dst := .delivered, guard := some (.always), label := none }
  ]

def stepTable : List (State × Event × StepResult State) :=
  states.flatMap fun s => alphabet.map fun e =>
    (s, e, transitionStep transitions s e [])

/-- The coverage matrix of the declared S x Sigma grid (check.rs): every cell
is classified -- the engine's own totality statement, decided. -/
theorem coverage_matrix_is :
    coverageMatrix states alphabet transitions =
[
  (.drafted, .submit, .defined .in_review true)
, (.drafted, .approve, .noOp)
, (.drafted, .reject, .noOp)
, (.drafted, .start, .noOp)
, (.drafted, .deliver, .noOp)
, (.in_review, .submit, .noOp)
, (.in_review, .approve, .defined .approved true)
, (.in_review, .reject, .defined .rejected true)
, (.in_review, .start, .noOp)
, (.in_review, .deliver, .noOp)
, (.approved, .submit, .noOp)
, (.approved, .approve, .noOp)
, (.approved, .reject, .noOp)
, (.approved, .start, .defined .in_development true)
, (.approved, .deliver, .noOp)
, (.rejected, .submit, .noOp)
, (.rejected, .approve, .noOp)
, (.rejected, .reject, .noOp)
, (.rejected, .start, .noOp)
, (.rejected, .deliver, .noOp)
, (.in_development, .submit, .noOp)
, (.in_development, .approve, .noOp)
, (.in_development, .reject, .noOp)
, (.in_development, .start, .noOp)
, (.in_development, .deliver, .defined .delivered true)
, (.delivered, .submit, .noOp)
, (.delivered, .approve, .noOp)
, (.delivered, .reject, .noOp)
, (.delivered, .start, .noOp)
, (.delivered, .deliver, .noOp)
  ] := by decide

/-- The transition relation sampled on the empty payload: what the machine
does on every declared (state, event) cell when no signal field is sent. -/
theorem step_table_is : stepTable =
[
  (.drafted, .submit, .fired .in_review none)
, (.drafted, .approve, .noOp .noTransitionDefined)
, (.drafted, .reject, .noOp .noTransitionDefined)
, (.drafted, .start, .noOp .noTransitionDefined)
, (.drafted, .deliver, .noOp .noTransitionDefined)
, (.in_review, .submit, .noOp .noTransitionDefined)
, (.in_review, .approve, .fired .approved none)
, (.in_review, .reject, .fired .rejected none)
, (.in_review, .start, .noOp .noTransitionDefined)
, (.in_review, .deliver, .noOp .noTransitionDefined)
, (.approved, .submit, .noOp .noTransitionDefined)
, (.approved, .approve, .noOp .noTransitionDefined)
, (.approved, .reject, .noOp .noTransitionDefined)
, (.approved, .start, .fired .in_development none)
, (.approved, .deliver, .noOp .noTransitionDefined)
, (.rejected, .submit, .noOp .noTransitionDefined)
, (.rejected, .approve, .noOp .noTransitionDefined)
, (.rejected, .reject, .noOp .noTransitionDefined)
, (.rejected, .start, .noOp .noTransitionDefined)
, (.rejected, .deliver, .noOp .noTransitionDefined)
, (.in_development, .submit, .noOp .noTransitionDefined)
, (.in_development, .approve, .noOp .noTransitionDefined)
, (.in_development, .reject, .noOp .noTransitionDefined)
, (.in_development, .start, .noOp .noTransitionDefined)
, (.in_development, .deliver, .fired .delivered none)
, (.delivered, .submit, .noOp .noTransitionDefined)
, (.delivered, .approve, .noOp .noTransitionDefined)
, (.delivered, .reject, .noOp .noTransitionDefined)
, (.delivered, .start, .noOp .noTransitionDefined)
, (.delivered, .deliver, .noOp .noTransitionDefined)
  ] := by decide

/-- List-level certificate: every declared transition targets a declared
state (the TransitionToUndeclared refusal, decided over the table; at the
type level the inductive `State` encoding makes it structural). -/
theorem targets_declared :
    transitions.all (fun tr => states.contains tr.dst) = true := by decide

/-! ## Reachability invariant + no dead state -/

/-- `drafted` is reachable from the initial state. -/
theorem reach_drafted : Reachable transitions initial .drafted :=
  Reachable.init

/-- `in_review` is reachable from the initial state. -/
theorem reach_in_review : Reachable transitions initial .in_review :=
  Reachable.step Reachable.init (by decide : transitionStep transitions .drafted .submit [] = StepResult.fired .in_review none)

/-- `approved` is reachable from the initial state. -/
theorem reach_approved : Reachable transitions initial .approved :=
  Reachable.step (
    Reachable.step Reachable.init (by decide : transitionStep transitions .drafted .submit [] = StepResult.fired .in_review none)
) (by decide : transitionStep transitions .in_review .approve [] = StepResult.fired .approved none)

/-- `rejected` is reachable from the initial state. -/
theorem reach_rejected : Reachable transitions initial .rejected :=
  Reachable.step (
    Reachable.step Reachable.init (by decide : transitionStep transitions .drafted .submit [] = StepResult.fired .in_review none)
) (by decide : transitionStep transitions .in_review .reject [] = StepResult.fired .rejected none)

/-- `in_development` is reachable from the initial state. -/
theorem reach_in_development : Reachable transitions initial .in_development :=
  Reachable.step (
    Reachable.step (
        Reachable.step Reachable.init (by decide : transitionStep transitions .drafted .submit [] = StepResult.fired .in_review none)
    ) (by decide : transitionStep transitions .in_review .approve [] = StepResult.fired .approved none)
) (by decide : transitionStep transitions .approved .start [] = StepResult.fired .in_development none)

/-- `delivered` is reachable from the initial state. -/
theorem reach_delivered : Reachable transitions initial .delivered :=
  Reachable.step (
    Reachable.step (
        Reachable.step (
            Reachable.step Reachable.init (by decide : transitionStep transitions .drafted .submit [] = StepResult.fired .in_review none)
        ) (by decide : transitionStep transitions .in_review .approve [] = StepResult.fired .approved none)
    ) (by decide : transitionStep transitions .approved .start [] = StepResult.fired .in_development none)
) (by decide : transitionStep transitions .in_development .deliver [] = StepResult.fired .delivered none)

theorem no_dead_state (s : State) : Reachable transitions initial s := by
  cases s
  exact reach_drafted
  exact reach_in_review
  exact reach_approved
  exact reach_rejected
  exact reach_in_development
  exact reach_delivered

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

end Formal.Machine.spec_proposal
