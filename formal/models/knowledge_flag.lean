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

namespace Formal.Machine.knowledge_flag

open Formal

inductive State where
  | open
  | curated
  | dismissed

deriving instance DecidableEq, BEq, Repr for State

inductive Event where
  | Adopt
  | Dismiss
  | Reraise
  | ReraiseChanged

deriving instance DecidableEq, BEq, Repr for Event

def states : List State := [.open, .curated, .dismissed]

def alphabet : List Event := [.Adopt, .Dismiss, .Reraise, .ReraiseChanged]

def initial : State := .open

def finals : List State := []

def transitions : List (TransitionRec State Event) :=
[
  { src := .open, event := .Adopt, dst := .curated, guard := some (.always), label := none }
, { src := .open, event := .Dismiss, dst := .dismissed, guard := some (.always), label := none }
, { src := .curated, event := .Reraise, dst := .open, guard := some (.always), label := none }
, { src := .dismissed, event := .ReraiseChanged, dst := .open, guard := some (.always), label := none }
  ]

def stepTable : List (State × Event × StepResult State) :=
  states.flatMap fun s => alphabet.map fun e =>
    (s, e, transitionStep transitions s e [])

/-- The coverage matrix of the declared S x Sigma grid (check.rs): every cell
is classified -- the engine's own totality statement, decided. -/
theorem coverage_matrix_is :
    coverageMatrix states alphabet transitions =
[
  (.open, .Adopt, .defined .curated true)
, (.open, .Dismiss, .defined .dismissed true)
, (.open, .Reraise, .noOp)
, (.open, .ReraiseChanged, .noOp)
, (.curated, .Adopt, .noOp)
, (.curated, .Dismiss, .noOp)
, (.curated, .Reraise, .defined .open true)
, (.curated, .ReraiseChanged, .noOp)
, (.dismissed, .Adopt, .noOp)
, (.dismissed, .Dismiss, .noOp)
, (.dismissed, .Reraise, .noOp)
, (.dismissed, .ReraiseChanged, .defined .open true)
  ] := by decide

/-- The transition relation sampled on the empty payload: what the machine
does on every declared (state, event) cell when no signal field is sent. -/
theorem step_table_is : stepTable =
[
  (.open, .Adopt, .fired .curated none)
, (.open, .Dismiss, .fired .dismissed none)
, (.open, .Reraise, .noOp .noTransitionDefined)
, (.open, .ReraiseChanged, .noOp .noTransitionDefined)
, (.curated, .Adopt, .noOp .noTransitionDefined)
, (.curated, .Dismiss, .noOp .noTransitionDefined)
, (.curated, .Reraise, .fired .open none)
, (.curated, .ReraiseChanged, .noOp .noTransitionDefined)
, (.dismissed, .Adopt, .noOp .noTransitionDefined)
, (.dismissed, .Dismiss, .noOp .noTransitionDefined)
, (.dismissed, .Reraise, .noOp .noTransitionDefined)
, (.dismissed, .ReraiseChanged, .fired .open none)
  ] := by decide

/-- List-level certificate: every declared transition targets a declared
state (the TransitionToUndeclared refusal, decided over the table; at the
type level the inductive `State` encoding makes it structural). -/
theorem targets_declared :
    transitions.all (fun tr => states.contains tr.dst) = true := by decide

/-! ## Reachability invariant + no dead state -/

/-- `open` is reachable from the initial state. -/
theorem reach_open : Reachable transitions initial .open :=
  Reachable.init

/-- `curated` is reachable from the initial state. -/
theorem reach_curated : Reachable transitions initial .curated :=
  Reachable.step Reachable.init (by decide : transitionStep transitions .open .Adopt [] = StepResult.fired .curated none)

/-- `dismissed` is reachable from the initial state. -/
theorem reach_dismissed : Reachable transitions initial .dismissed :=
  Reachable.step Reachable.init (by decide : transitionStep transitions .open .Dismiss [] = StepResult.fired .dismissed none)

theorem no_dead_state (s : State) : Reachable transitions initial s := by
  cases s
  exact reach_open
  exact reach_curated
  exact reach_dismissed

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

end Formal.Machine.knowledge_flag
