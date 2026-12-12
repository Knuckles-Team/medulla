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

namespace Formal.Machine.claim

open Formal

inductive State where
  | proposed
  | supported
  | contested
  | accepted
  | retired

deriving instance DecidableEq, BEq, Repr for State

inductive Event where
  | advance
  | record_evidence

deriving instance DecidableEq, BEq, Repr for Event

def states : List State := [.proposed, .supported, .contested, .accepted, .retired]

def alphabet : List Event := [.advance, .record_evidence]

def initial : State := .proposed

def finals : List State := [.retired]

def transitions : List (TransitionRec State Event) :=
[
  { src := .proposed, event := .advance, dst := .supported, guard := some (.conjunction (.eventEq "to" (.string "supported")) (.eventEq "guard_met" (.bool true))), label := none }
, { src := .proposed, event := .advance, dst := .contested, guard := some (.conjunction (.eventEq "to" (.string "contested")) (.eventEq "guard_met" (.bool true))), label := none }
, { src := .proposed, event := .advance, dst := .retired, guard := some (.conjunction (.eventEq "to" (.string "retired")) (.eventEq "guard_met" (.bool true))), label := none }
, { src := .supported, event := .advance, dst := .accepted, guard := some (.conjunction (.eventEq "to" (.string "accepted")) (.eventEq "guard_met" (.bool true))), label := none }
, { src := .supported, event := .advance, dst := .contested, guard := some (.conjunction (.eventEq "to" (.string "contested")) (.eventEq "guard_met" (.bool true))), label := none }
, { src := .supported, event := .advance, dst := .retired, guard := some (.conjunction (.eventEq "to" (.string "retired")) (.eventEq "guard_met" (.bool true))), label := none }
, { src := .contested, event := .advance, dst := .supported, guard := some (.conjunction (.eventEq "to" (.string "supported")) (.eventEq "guard_met" (.bool true))), label := none }
, { src := .contested, event := .advance, dst := .retired, guard := some (.conjunction (.eventEq "to" (.string "retired")) (.eventEq "guard_met" (.bool true))), label := none }
, { src := .accepted, event := .advance, dst := .contested, guard := some (.conjunction (.eventEq "to" (.string "contested")) (.eventEq "guard_met" (.bool true))), label := none }
, { src := .accepted, event := .advance, dst := .retired, guard := some (.conjunction (.eventEq "to" (.string "retired")) (.eventEq "guard_met" (.bool true))), label := none }
, { src := .proposed, event := .record_evidence, dst := .proposed, guard := some (.always), label := none }
, { src := .supported, event := .record_evidence, dst := .supported, guard := some (.always), label := none }
, { src := .contested, event := .record_evidence, dst := .contested, guard := some (.always), label := none }
, { src := .accepted, event := .record_evidence, dst := .accepted, guard := some (.always), label := none }
  ]

def stepTable : List (State × Event × StepResult State) :=
  states.flatMap fun s => alphabet.map fun e =>
    (s, e, transitionStep transitions s e [])

/-- The coverage matrix of the declared S x Sigma grid (check.rs): every cell
is classified -- the engine's own totality statement, decided. -/
theorem coverage_matrix_is :
    coverageMatrix states alphabet transitions =
[
  (.proposed, .advance, .definedMany [.supported, .contested, .retired])
, (.proposed, .record_evidence, .defined .proposed true)
, (.supported, .advance, .definedMany [.accepted, .contested, .retired])
, (.supported, .record_evidence, .defined .supported true)
, (.contested, .advance, .definedMany [.supported, .retired])
, (.contested, .record_evidence, .defined .contested true)
, (.accepted, .advance, .definedMany [.contested, .retired])
, (.accepted, .record_evidence, .defined .accepted true)
, (.retired, .advance, .noOp)
, (.retired, .record_evidence, .noOp)
  ] := by decide

/-- The transition relation sampled on the empty payload: what the machine
does on every declared (state, event) cell when no signal field is sent. -/
theorem step_table_is : stepTable =
[
  (.proposed, .advance, .noOp .allGuardsFalse)
, (.proposed, .record_evidence, .fired .proposed none)
, (.supported, .advance, .noOp .allGuardsFalse)
, (.supported, .record_evidence, .fired .supported none)
, (.contested, .advance, .noOp .allGuardsFalse)
, (.contested, .record_evidence, .fired .contested none)
, (.accepted, .advance, .noOp .allGuardsFalse)
, (.accepted, .record_evidence, .fired .accepted none)
, (.retired, .advance, .noOp .noTransitionDefined)
, (.retired, .record_evidence, .noOp .noTransitionDefined)
  ] := by decide

/-- List-level certificate: every declared transition targets a declared
state (the TransitionToUndeclared refusal, decided over the table; at the
type level the inductive `State` encoding makes it structural). -/
theorem targets_declared :
    transitions.all (fun tr => states.contains tr.dst) = true := by decide

/-! ## Reachability invariant + no dead state -/

/-- `proposed` is reachable from the initial state. -/
theorem reach_proposed : Reachable transitions initial .proposed :=
  Reachable.init

/-- `supported` is reachable from the initial state. -/
theorem reach_supported : Reachable transitions initial .supported :=
  Reachable.step Reachable.init (by decide : transitionStep transitions .proposed .advance [
  ("to", (.string "supported"))
  ,   ("guard_met", (.bool true))
  ] = StepResult.fired .supported none)

/-- `contested` is reachable from the initial state. -/
theorem reach_contested : Reachable transitions initial .contested :=
  Reachable.step Reachable.init (by decide : transitionStep transitions .proposed .advance [
  ("to", (.string "contested"))
  ,   ("guard_met", (.bool true))
  ] = StepResult.fired .contested none)

/-- `accepted` is reachable from the initial state. -/
theorem reach_accepted : Reachable transitions initial .accepted :=
  Reachable.step (
    Reachable.step Reachable.init (by decide : transitionStep transitions .proposed .advance [
      ("to", (.string "supported"))
      ,   ("guard_met", (.bool true))
      ] = StepResult.fired .supported none)
) (by decide : transitionStep transitions .supported .advance [
  ("to", (.string "accepted"))
  ,   ("guard_met", (.bool true))
  ] = StepResult.fired .accepted none)

/-- `retired` is reachable from the initial state. -/
theorem reach_retired : Reachable transitions initial .retired :=
  Reachable.step Reachable.init (by decide : transitionStep transitions .proposed .advance [
  ("to", (.string "retired"))
  ,   ("guard_met", (.bool true))
  ] = StepResult.fired .retired none)

theorem no_dead_state (s : State) : Reachable transitions initial s := by
  cases s
  exact reach_proposed
  exact reach_supported
  exact reach_contested
  exact reach_accepted
  exact reach_retired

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

end Formal.Machine.claim
