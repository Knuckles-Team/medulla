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

namespace Formal.Machine.friction

open Formal

inductive State where
  | reported
  | triaged
  | root_caused
  | fixed
  | evaluated
  | approved
  | measured
  | regression_checked
  | closed
  | rejected

deriving instance DecidableEq, BEq, Repr for State

inductive Event where
  | Triage
  | RootCause
  | Fix
  | Evaluate
  | Approve
  | Measure
  | CheckRegression
  | Close
  | Reject

deriving instance DecidableEq, BEq, Repr for Event

def states : List State := [.reported, .triaged, .root_caused, .fixed, .evaluated, .approved, .measured, .regression_checked, .closed, .rejected]

def alphabet : List Event := [.Triage, .RootCause, .Fix, .Evaluate, .Approve, .Measure, .CheckRegression, .Close, .Reject]

def initial : State := .reported

def finals : List State := [.closed, .rejected]

def transitions : List (TransitionRec State Event) :=
[
  { src := .reported, event := .Triage, dst := .triaged, guard := some (.always), label := none }
, { src := .triaged, event := .RootCause, dst := .root_caused, guard := some (.always), label := none }
, { src := .root_caused, event := .Fix, dst := .fixed, guard := some (.always), label := none }
, { src := .fixed, event := .Evaluate, dst := .evaluated, guard := some (.always), label := none }
, { src := .evaluated, event := .Approve, dst := .approved, guard := some (.always), label := none }
, { src := .approved, event := .Measure, dst := .measured, guard := some (.always), label := none }
, { src := .measured, event := .CheckRegression, dst := .regression_checked, guard := some (.always), label := none }
, { src := .regression_checked, event := .Close, dst := .closed, guard := some (.always), label := none }
, { src := .reported, event := .Reject, dst := .rejected, guard := some (.always), label := none }
, { src := .triaged, event := .Reject, dst := .rejected, guard := some (.always), label := none }
, { src := .root_caused, event := .Reject, dst := .rejected, guard := some (.always), label := none }
, { src := .fixed, event := .Reject, dst := .rejected, guard := some (.always), label := none }
, { src := .evaluated, event := .Reject, dst := .rejected, guard := some (.always), label := none }
  ]

def stepTable : List (State × Event × StepResult State) :=
  states.flatMap fun s => alphabet.map fun e =>
    (s, e, transitionStep transitions s e [])

/-- The coverage matrix of the declared S x Sigma grid (check.rs): every cell
is classified -- the engine's own totality statement, decided. -/
theorem coverage_matrix_is :
    coverageMatrix states alphabet transitions =
[
  (.reported, .Triage, .defined .triaged true)
, (.reported, .RootCause, .noOp)
, (.reported, .Fix, .noOp)
, (.reported, .Evaluate, .noOp)
, (.reported, .Approve, .noOp)
, (.reported, .Measure, .noOp)
, (.reported, .CheckRegression, .noOp)
, (.reported, .Close, .noOp)
, (.reported, .Reject, .defined .rejected true)
, (.triaged, .Triage, .noOp)
, (.triaged, .RootCause, .defined .root_caused true)
, (.triaged, .Fix, .noOp)
, (.triaged, .Evaluate, .noOp)
, (.triaged, .Approve, .noOp)
, (.triaged, .Measure, .noOp)
, (.triaged, .CheckRegression, .noOp)
, (.triaged, .Close, .noOp)
, (.triaged, .Reject, .defined .rejected true)
, (.root_caused, .Triage, .noOp)
, (.root_caused, .RootCause, .noOp)
, (.root_caused, .Fix, .defined .fixed true)
, (.root_caused, .Evaluate, .noOp)
, (.root_caused, .Approve, .noOp)
, (.root_caused, .Measure, .noOp)
, (.root_caused, .CheckRegression, .noOp)
, (.root_caused, .Close, .noOp)
, (.root_caused, .Reject, .defined .rejected true)
, (.fixed, .Triage, .noOp)
, (.fixed, .RootCause, .noOp)
, (.fixed, .Fix, .noOp)
, (.fixed, .Evaluate, .defined .evaluated true)
, (.fixed, .Approve, .noOp)
, (.fixed, .Measure, .noOp)
, (.fixed, .CheckRegression, .noOp)
, (.fixed, .Close, .noOp)
, (.fixed, .Reject, .defined .rejected true)
, (.evaluated, .Triage, .noOp)
, (.evaluated, .RootCause, .noOp)
, (.evaluated, .Fix, .noOp)
, (.evaluated, .Evaluate, .noOp)
, (.evaluated, .Approve, .defined .approved true)
, (.evaluated, .Measure, .noOp)
, (.evaluated, .CheckRegression, .noOp)
, (.evaluated, .Close, .noOp)
, (.evaluated, .Reject, .defined .rejected true)
, (.approved, .Triage, .noOp)
, (.approved, .RootCause, .noOp)
, (.approved, .Fix, .noOp)
, (.approved, .Evaluate, .noOp)
, (.approved, .Approve, .noOp)
, (.approved, .Measure, .defined .measured true)
, (.approved, .CheckRegression, .noOp)
, (.approved, .Close, .noOp)
, (.approved, .Reject, .noOp)
, (.measured, .Triage, .noOp)
, (.measured, .RootCause, .noOp)
, (.measured, .Fix, .noOp)
, (.measured, .Evaluate, .noOp)
, (.measured, .Approve, .noOp)
, (.measured, .Measure, .noOp)
, (.measured, .CheckRegression, .defined .regression_checked true)
, (.measured, .Close, .noOp)
, (.measured, .Reject, .noOp)
, (.regression_checked, .Triage, .noOp)
, (.regression_checked, .RootCause, .noOp)
, (.regression_checked, .Fix, .noOp)
, (.regression_checked, .Evaluate, .noOp)
, (.regression_checked, .Approve, .noOp)
, (.regression_checked, .Measure, .noOp)
, (.regression_checked, .CheckRegression, .noOp)
, (.regression_checked, .Close, .defined .closed true)
, (.regression_checked, .Reject, .noOp)
, (.closed, .Triage, .noOp)
, (.closed, .RootCause, .noOp)
, (.closed, .Fix, .noOp)
, (.closed, .Evaluate, .noOp)
, (.closed, .Approve, .noOp)
, (.closed, .Measure, .noOp)
, (.closed, .CheckRegression, .noOp)
, (.closed, .Close, .noOp)
, (.closed, .Reject, .noOp)
, (.rejected, .Triage, .noOp)
, (.rejected, .RootCause, .noOp)
, (.rejected, .Fix, .noOp)
, (.rejected, .Evaluate, .noOp)
, (.rejected, .Approve, .noOp)
, (.rejected, .Measure, .noOp)
, (.rejected, .CheckRegression, .noOp)
, (.rejected, .Close, .noOp)
, (.rejected, .Reject, .noOp)
  ] := by decide

/-- The transition relation sampled on the empty payload: what the machine
does on every declared (state, event) cell when no signal field is sent. -/
theorem step_table_is : stepTable =
[
  (.reported, .Triage, .fired .triaged none)
, (.reported, .RootCause, .noOp .noTransitionDefined)
, (.reported, .Fix, .noOp .noTransitionDefined)
, (.reported, .Evaluate, .noOp .noTransitionDefined)
, (.reported, .Approve, .noOp .noTransitionDefined)
, (.reported, .Measure, .noOp .noTransitionDefined)
, (.reported, .CheckRegression, .noOp .noTransitionDefined)
, (.reported, .Close, .noOp .noTransitionDefined)
, (.reported, .Reject, .fired .rejected none)
, (.triaged, .Triage, .noOp .noTransitionDefined)
, (.triaged, .RootCause, .fired .root_caused none)
, (.triaged, .Fix, .noOp .noTransitionDefined)
, (.triaged, .Evaluate, .noOp .noTransitionDefined)
, (.triaged, .Approve, .noOp .noTransitionDefined)
, (.triaged, .Measure, .noOp .noTransitionDefined)
, (.triaged, .CheckRegression, .noOp .noTransitionDefined)
, (.triaged, .Close, .noOp .noTransitionDefined)
, (.triaged, .Reject, .fired .rejected none)
, (.root_caused, .Triage, .noOp .noTransitionDefined)
, (.root_caused, .RootCause, .noOp .noTransitionDefined)
, (.root_caused, .Fix, .fired .fixed none)
, (.root_caused, .Evaluate, .noOp .noTransitionDefined)
, (.root_caused, .Approve, .noOp .noTransitionDefined)
, (.root_caused, .Measure, .noOp .noTransitionDefined)
, (.root_caused, .CheckRegression, .noOp .noTransitionDefined)
, (.root_caused, .Close, .noOp .noTransitionDefined)
, (.root_caused, .Reject, .fired .rejected none)
, (.fixed, .Triage, .noOp .noTransitionDefined)
, (.fixed, .RootCause, .noOp .noTransitionDefined)
, (.fixed, .Fix, .noOp .noTransitionDefined)
, (.fixed, .Evaluate, .fired .evaluated none)
, (.fixed, .Approve, .noOp .noTransitionDefined)
, (.fixed, .Measure, .noOp .noTransitionDefined)
, (.fixed, .CheckRegression, .noOp .noTransitionDefined)
, (.fixed, .Close, .noOp .noTransitionDefined)
, (.fixed, .Reject, .fired .rejected none)
, (.evaluated, .Triage, .noOp .noTransitionDefined)
, (.evaluated, .RootCause, .noOp .noTransitionDefined)
, (.evaluated, .Fix, .noOp .noTransitionDefined)
, (.evaluated, .Evaluate, .noOp .noTransitionDefined)
, (.evaluated, .Approve, .fired .approved none)
, (.evaluated, .Measure, .noOp .noTransitionDefined)
, (.evaluated, .CheckRegression, .noOp .noTransitionDefined)
, (.evaluated, .Close, .noOp .noTransitionDefined)
, (.evaluated, .Reject, .fired .rejected none)
, (.approved, .Triage, .noOp .noTransitionDefined)
, (.approved, .RootCause, .noOp .noTransitionDefined)
, (.approved, .Fix, .noOp .noTransitionDefined)
, (.approved, .Evaluate, .noOp .noTransitionDefined)
, (.approved, .Approve, .noOp .noTransitionDefined)
, (.approved, .Measure, .fired .measured none)
, (.approved, .CheckRegression, .noOp .noTransitionDefined)
, (.approved, .Close, .noOp .noTransitionDefined)
, (.approved, .Reject, .noOp .noTransitionDefined)
, (.measured, .Triage, .noOp .noTransitionDefined)
, (.measured, .RootCause, .noOp .noTransitionDefined)
, (.measured, .Fix, .noOp .noTransitionDefined)
, (.measured, .Evaluate, .noOp .noTransitionDefined)
, (.measured, .Approve, .noOp .noTransitionDefined)
, (.measured, .Measure, .noOp .noTransitionDefined)
, (.measured, .CheckRegression, .fired .regression_checked none)
, (.measured, .Close, .noOp .noTransitionDefined)
, (.measured, .Reject, .noOp .noTransitionDefined)
, (.regression_checked, .Triage, .noOp .noTransitionDefined)
, (.regression_checked, .RootCause, .noOp .noTransitionDefined)
, (.regression_checked, .Fix, .noOp .noTransitionDefined)
, (.regression_checked, .Evaluate, .noOp .noTransitionDefined)
, (.regression_checked, .Approve, .noOp .noTransitionDefined)
, (.regression_checked, .Measure, .noOp .noTransitionDefined)
, (.regression_checked, .CheckRegression, .noOp .noTransitionDefined)
, (.regression_checked, .Close, .fired .closed none)
, (.regression_checked, .Reject, .noOp .noTransitionDefined)
, (.closed, .Triage, .noOp .noTransitionDefined)
, (.closed, .RootCause, .noOp .noTransitionDefined)
, (.closed, .Fix, .noOp .noTransitionDefined)
, (.closed, .Evaluate, .noOp .noTransitionDefined)
, (.closed, .Approve, .noOp .noTransitionDefined)
, (.closed, .Measure, .noOp .noTransitionDefined)
, (.closed, .CheckRegression, .noOp .noTransitionDefined)
, (.closed, .Close, .noOp .noTransitionDefined)
, (.closed, .Reject, .noOp .noTransitionDefined)
, (.rejected, .Triage, .noOp .noTransitionDefined)
, (.rejected, .RootCause, .noOp .noTransitionDefined)
, (.rejected, .Fix, .noOp .noTransitionDefined)
, (.rejected, .Evaluate, .noOp .noTransitionDefined)
, (.rejected, .Approve, .noOp .noTransitionDefined)
, (.rejected, .Measure, .noOp .noTransitionDefined)
, (.rejected, .CheckRegression, .noOp .noTransitionDefined)
, (.rejected, .Close, .noOp .noTransitionDefined)
, (.rejected, .Reject, .noOp .noTransitionDefined)
  ] := by decide

/-- List-level certificate: every declared transition targets a declared
state (the TransitionToUndeclared refusal, decided over the table; at the
type level the inductive `State` encoding makes it structural). -/
theorem targets_declared :
    transitions.all (fun tr => states.contains tr.dst) = true := by decide

/-! ## Reachability invariant + no dead state -/

/-- `reported` is reachable from the initial state. -/
theorem reach_reported : Reachable transitions initial .reported :=
  Reachable.init

/-- `triaged` is reachable from the initial state. -/
theorem reach_triaged : Reachable transitions initial .triaged :=
  Reachable.step Reachable.init (by decide : transitionStep transitions .reported .Triage [] = StepResult.fired .triaged none)

/-- `root_caused` is reachable from the initial state. -/
theorem reach_root_caused : Reachable transitions initial .root_caused :=
  Reachable.step (
    Reachable.step Reachable.init (by decide : transitionStep transitions .reported .Triage [] = StepResult.fired .triaged none)
) (by decide : transitionStep transitions .triaged .RootCause [] = StepResult.fired .root_caused none)

/-- `fixed` is reachable from the initial state. -/
theorem reach_fixed : Reachable transitions initial .fixed :=
  Reachable.step (
    Reachable.step (
        Reachable.step Reachable.init (by decide : transitionStep transitions .reported .Triage [] = StepResult.fired .triaged none)
    ) (by decide : transitionStep transitions .triaged .RootCause [] = StepResult.fired .root_caused none)
) (by decide : transitionStep transitions .root_caused .Fix [] = StepResult.fired .fixed none)

/-- `evaluated` is reachable from the initial state. -/
theorem reach_evaluated : Reachable transitions initial .evaluated :=
  Reachable.step (
    Reachable.step (
        Reachable.step (
            Reachable.step Reachable.init (by decide : transitionStep transitions .reported .Triage [] = StepResult.fired .triaged none)
        ) (by decide : transitionStep transitions .triaged .RootCause [] = StepResult.fired .root_caused none)
    ) (by decide : transitionStep transitions .root_caused .Fix [] = StepResult.fired .fixed none)
) (by decide : transitionStep transitions .fixed .Evaluate [] = StepResult.fired .evaluated none)

/-- `approved` is reachable from the initial state. -/
theorem reach_approved : Reachable transitions initial .approved :=
  Reachable.step (
    Reachable.step (
        Reachable.step (
            Reachable.step (
                Reachable.step Reachable.init (by decide : transitionStep transitions .reported .Triage [] = StepResult.fired .triaged none)
            ) (by decide : transitionStep transitions .triaged .RootCause [] = StepResult.fired .root_caused none)
        ) (by decide : transitionStep transitions .root_caused .Fix [] = StepResult.fired .fixed none)
    ) (by decide : transitionStep transitions .fixed .Evaluate [] = StepResult.fired .evaluated none)
) (by decide : transitionStep transitions .evaluated .Approve [] = StepResult.fired .approved none)

/-- `measured` is reachable from the initial state. -/
theorem reach_measured : Reachable transitions initial .measured :=
  Reachable.step (
    Reachable.step (
        Reachable.step (
            Reachable.step (
                Reachable.step (
                    Reachable.step Reachable.init (by decide : transitionStep transitions .reported .Triage [] = StepResult.fired .triaged none)
                ) (by decide : transitionStep transitions .triaged .RootCause [] = StepResult.fired .root_caused none)
            ) (by decide : transitionStep transitions .root_caused .Fix [] = StepResult.fired .fixed none)
        ) (by decide : transitionStep transitions .fixed .Evaluate [] = StepResult.fired .evaluated none)
    ) (by decide : transitionStep transitions .evaluated .Approve [] = StepResult.fired .approved none)
) (by decide : transitionStep transitions .approved .Measure [] = StepResult.fired .measured none)

/-- `regression_checked` is reachable from the initial state. -/
theorem reach_regression_checked : Reachable transitions initial .regression_checked :=
  Reachable.step (
    Reachable.step (
        Reachable.step (
            Reachable.step (
                Reachable.step (
                    Reachable.step (
                        Reachable.step Reachable.init (by decide : transitionStep transitions .reported .Triage [] = StepResult.fired .triaged none)
                    ) (by decide : transitionStep transitions .triaged .RootCause [] = StepResult.fired .root_caused none)
                ) (by decide : transitionStep transitions .root_caused .Fix [] = StepResult.fired .fixed none)
            ) (by decide : transitionStep transitions .fixed .Evaluate [] = StepResult.fired .evaluated none)
        ) (by decide : transitionStep transitions .evaluated .Approve [] = StepResult.fired .approved none)
    ) (by decide : transitionStep transitions .approved .Measure [] = StepResult.fired .measured none)
) (by decide : transitionStep transitions .measured .CheckRegression [] = StepResult.fired .regression_checked none)

/-- `closed` is reachable from the initial state. -/
theorem reach_closed : Reachable transitions initial .closed :=
  Reachable.step (
    Reachable.step (
        Reachable.step (
            Reachable.step (
                Reachable.step (
                    Reachable.step (
                        Reachable.step (
                            Reachable.step Reachable.init (by decide : transitionStep transitions .reported .Triage [] = StepResult.fired .triaged none)
                        ) (by decide : transitionStep transitions .triaged .RootCause [] = StepResult.fired .root_caused none)
                    ) (by decide : transitionStep transitions .root_caused .Fix [] = StepResult.fired .fixed none)
                ) (by decide : transitionStep transitions .fixed .Evaluate [] = StepResult.fired .evaluated none)
            ) (by decide : transitionStep transitions .evaluated .Approve [] = StepResult.fired .approved none)
        ) (by decide : transitionStep transitions .approved .Measure [] = StepResult.fired .measured none)
    ) (by decide : transitionStep transitions .measured .CheckRegression [] = StepResult.fired .regression_checked none)
) (by decide : transitionStep transitions .regression_checked .Close [] = StepResult.fired .closed none)

/-- `rejected` is reachable from the initial state. -/
theorem reach_rejected : Reachable transitions initial .rejected :=
  Reachable.step Reachable.init (by decide : transitionStep transitions .reported .Reject [] = StepResult.fired .rejected none)

theorem no_dead_state (s : State) : Reachable transitions initial s := by
  cases s
  exact reach_reported
  exact reach_triaged
  exact reach_root_caused
  exact reach_fixed
  exact reach_evaluated
  exact reach_approved
  exact reach_measured
  exact reach_regression_checked
  exact reach_closed
  exact reach_rejected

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

end Formal.Machine.friction
