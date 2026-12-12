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

namespace Formal.Machine.agent_lifecycle

open Formal

inductive State where
  | dormant
  | active
  | terminated

deriving instance DecidableEq, BEq, Repr for State

inductive Event where
  | activate
  | deactivate
  | terminate

deriving instance DecidableEq, BEq, Repr for Event

def states : List State := [.dormant, .active, .terminated]

def alphabet : List Event := [.activate, .deactivate, .terminate]

def initial : State := .dormant

def finals : List State := [.terminated]

def transitions : List (TransitionRec State Event) :=
[
  { src := .dormant, event := .activate, dst := .active, guard := some (.always), label := none }
, { src := .active, event := .deactivate, dst := .dormant, guard := some (.always), label := none }
, { src := .dormant, event := .terminate, dst := .terminated, guard := some (.always), label := none }
, { src := .active, event := .terminate, dst := .terminated, guard := some (.always), label := none }
  ]

def stepTable : List (State × Event × StepResult State) :=
  states.flatMap fun s => alphabet.map fun e =>
    (s, e, transitionStep transitions s e [])

/-- The coverage matrix of the declared S x Sigma grid (check.rs): every cell
is classified -- the engine's own totality statement, decided. -/
theorem coverage_matrix_is :
    coverageMatrix states alphabet transitions =
[
  (.dormant, .activate, .defined .active true)
, (.dormant, .deactivate, .noOp)
, (.dormant, .terminate, .defined .terminated true)
, (.active, .activate, .noOp)
, (.active, .deactivate, .defined .dormant true)
, (.active, .terminate, .defined .terminated true)
, (.terminated, .activate, .noOp)
, (.terminated, .deactivate, .noOp)
, (.terminated, .terminate, .noOp)
  ] := by decide

/-- The transition relation sampled on the empty payload: what the machine
does on every declared (state, event) cell when no signal field is sent. -/
theorem step_table_is : stepTable =
[
  (.dormant, .activate, .fired .active none)
, (.dormant, .deactivate, .noOp .noTransitionDefined)
, (.dormant, .terminate, .fired .terminated none)
, (.active, .activate, .noOp .noTransitionDefined)
, (.active, .deactivate, .fired .dormant none)
, (.active, .terminate, .fired .terminated none)
, (.terminated, .activate, .noOp .noTransitionDefined)
, (.terminated, .deactivate, .noOp .noTransitionDefined)
, (.terminated, .terminate, .noOp .noTransitionDefined)
  ] := by decide

/-- List-level certificate: every declared transition targets a declared
state (the TransitionToUndeclared refusal, decided over the table; at the
type level the inductive `State` encoding makes it structural). -/
theorem targets_declared :
    transitions.all (fun tr => states.contains tr.dst) = true := by decide

/-! ## Reachability invariant + no dead state -/

/-- `dormant` is reachable from the initial state. -/
theorem reach_dormant : Reachable transitions initial .dormant :=
  Reachable.init

/-- `active` is reachable from the initial state. -/
theorem reach_active : Reachable transitions initial .active :=
  Reachable.step Reachable.init (by decide : transitionStep transitions .dormant .activate [] = StepResult.fired .active none)

/-- `terminated` is reachable from the initial state. -/
theorem reach_terminated : Reachable transitions initial .terminated :=
  Reachable.step Reachable.init (by decide : transitionStep transitions .dormant .terminate [] = StepResult.fired .terminated none)

theorem no_dead_state (s : State) : Reachable transitions initial s := by
  cases s
  exact reach_dormant
  exact reach_active
  exact reach_terminated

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

end Formal.Machine.agent_lifecycle
