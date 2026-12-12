import Lean

/-!
# Engine semantics of the medulla statechart, mirrored for the generated models

MEDULLA-FORMAL-VERIFICATION-R001.8. This file is the ONE hand-written mirror of
the three engine sources the generated models must agree with:

* `crates/medulla-statechart/src/transition.rs` — `transition`: the flat pure
  transition function. First candidate (declaration order) whose guard holds
  fires; no candidate (or every guard false) is a well-defined no-op that stays
  put; a malformed request (unknown state/event) is an error, which cannot
  occur on the declared grid of a validated chart.
* `crates/medulla-statechart/src/check.rs` — `coverage`/`coverage_matrix`:
  every `(state, event)` cell of the S × Σ grid is classified `defined`,
  `defined_many` or `no_op` (the `inherited` class of hierarchical charts
  cannot occur: every declared chart is flat, and the generator refuses a
  composite declaration).
* `crates/medulla-statechart/src/guard.rs` — the guard language, restricted to
  the payload-evaluable subset the declared machines use (`always`, `never`,
  `eventEq`, `all`, `any`, `not`). The context-reading guards (`exists`,
  `missing`, `eq`, `ne`, `gt`, `ge`, `lt`, `le`) are refused by the generator
  (`FORMAL_GUARD_UNSUPPORTED`); no declared machine uses one.

Actions (`Action::Assign`/`Log`/...) mutate the context, never the state, so
the transition RELATION models here carry no actions: the relation is the
`(state, event) -> outcome` mapping, which is what the three invariants and
the drift gate are about.

Nothing here compares guards or whole transitions for equality (the engine
never does either), so `Guard`/`TransitionRec` carry no `DecidableEq`: the
kernel's structural deriving cannot cross their `List` recursion. The data
types that the theorems DO compare (`StepResult`, `Coverage`, the machine's
`State`/`Event`) derive it.

Everything is Lean core only (no mathlib): finite data, `decide`, `rfl` and
the inductive definitions themselves.
-/

namespace Formal

/-- A JSON payload value. The declared charts use booleans, strings and
integers; floats are refused by the generator (they carry no exact equality
the kernel can decide). -/
inductive JsonValue where
  | bool (v : Bool)
  | string (v : String)
  | number (v : Int)
  deriving DecidableEq, BEq, Repr

/-- An event payload: the fields of the incoming event, in order. -/
def Payload := List (String × JsonValue)

/-- The guard language, payload-evaluable subset (see the module header).
The engine's `Guard::All`/`Guard::Any` carry a `List` of sub-guards; the
generator folds each list into a right-nested binary `conjunction`/
`disjunction` chain (`conjunctionEmpty`/`disjunctionEmpty` for the empty
list). The fold is semantic no change -- conjunction is associative and the
evaluation is pure -- but it makes `evalGuard` recurse over DIRECT subterms
only, which the equation compiler compiles structurally: a kernel-reducible
evaluation that `decide` can run. A recursion through a `List` field would
compile to well-founded recursion, whose `WellFounded.fix` the kernel cannot
reduce, and every decided step equation would get stuck. -/
inductive Guard where
  | always
  | never
  | eventEq (key : String) (value : JsonValue)
  | conjunction (lhs : Guard) (rhs : Guard)
  | disjunction (lhs : Guard) (rhs : Guard)
  | not (child : Guard)
  | conjunctionEmpty
  | disjunctionEmpty

/-- `Guard::eval` of `guard.rs`, restricted to the payload subset. Pure and
total: a guard can never diverge. Structurally recursive on `Guard` (see the
inductive's doc comment). -/
def evalGuard (g : Guard) (p : Payload) : Bool :=
  match g with
  | .always => true
  | .never => false
  | .eventEq key value => p.any fun (k, v) => k == key && v == value
  | .conjunction lhs rhs => evalGuard lhs p && evalGuard rhs p
  | .disjunction lhs rhs => evalGuard lhs p || evalGuard rhs p
  | .not child => !evalGuard child p
  | .conjunctionEmpty => true
  | .disjunctionEmpty => false

/-- Why a `(state, event)` produced no state change (`transition.rs`). -/
inductive NoOpReason where
  | noTransitionDefined
  | allGuardsFalse
  deriving DecidableEq, BEq, Repr

/-- The outcome of one `transition` call, state part only: a fired edge names
its target and label, a no-op names its reason. -/
inductive StepResult (State : Type) where
  | fired (target : State) (label : Option String)
  | noOp (reason : NoOpReason)
  deriving DecidableEq, BEq, Repr

/-- One row of the transition table (`model::Transition`, state part). The
Rust fields `from`/`to` are named `src`/`dst` here (`from` is a Lean keyword).
The declaration order is load-bearing: the first enabled edge fires. -/
structure TransitionRec (State Event : Type) where
  src : State
  event : Event
  dst : State
  guard : Option Guard
  label : Option String

/-- The candidate set of one `(state, event)` cell, in declaration order
(`StatechartDef::transitions_from`). -/
def candidates {State Event : Type} [DecidableEq State] [DecidableEq Event]
    (ts : List (TransitionRec State Event)) (s : State) (e : Event) :
    List (TransitionRec State Event) :=
  ts.filter fun t => t.src == s && t.event == e

/-- The no-op reason of a cell: `allGuardsFalse` when candidates exist but
none holds, `noTransitionDefined` when the cell has no candidate at all. -/
def noOpReason {State Event : Type} [DecidableEq State] [DecidableEq Event]
    (ts : List (TransitionRec State Event)) (s : State) (e : Event) : NoOpReason :=
  if (candidates ts s e).isEmpty then
    .noTransitionDefined
  else
    .allGuardsFalse

/-- A candidate edge holds when it carries no guard (an absent guard is
`Always`) or its guard evaluates true on the payload. -/
def guardHolds {State Event : Type} (c : TransitionRec State Event) (p : Payload) : Bool :=
  match c.guard with
  | none => true
  | some g => evalGuard g p

/-- The enabled candidates of one `(state, event)` call: the cell's candidates
whose guard holds on the payload, in declaration order. -/
def enabledCandidates {State Event : Type} [DecidableEq State] [DecidableEq Event]
    (ts : List (TransitionRec State Event)) (s : State) (e : Event) (p : Payload) :
    List (TransitionRec State Event) :=
  (candidates ts s e).filter fun c => guardHolds c p

/-- `transition.rs::transition`, flat semantics: the first candidate (in
declaration order) whose guard holds fires; otherwise the machine stays put.
On the declared grid of a validated chart this never errors (the error
branches need an unknown state/event or an undeclared target, both refused at
define time). -/
def transitionStep {State Event : Type} [DecidableEq State] [DecidableEq Event]
    (ts : List (TransitionRec State Event)) (s : State) (e : Event) (p : Payload) :
    StepResult State :=
  match enabledCandidates ts s e p with
  | [] => StepResult.noOp (noOpReason ts s e)
  | c :: _ => StepResult.fired c.dst c.label

/-- The coverage class of one cell (`check.rs::Coverage`, flat charts). -/
inductive Coverage (State : Type) where
  | defined (to : State) (guarded : Bool)
  | definedMany (tos : List State)
  | noOp
  deriving DecidableEq, BEq, Repr

/-- `check.rs::coverage` for a flat chart: no candidates is a no-op, one
candidate is `defined` (with its guarded flag), several are `defined_many`. -/
def coverage {State Event : Type} [DecidableEq State] [DecidableEq Event]
    (ts : List (TransitionRec State Event)) (s : State) (e : Event) : Coverage State :=
  match candidates ts s e with
  | [] => .noOp
  | [only] => .defined only.dst only.guard.isSome
  | many => .definedMany (many.map fun t => t.dst)

/-- `check.rs::coverage_matrix`: the FULL S × Σ grid, ordered by declared
state then declared alphabet symbol. Every cell is provably one of the three
classes, which is the engine's own totality statement (`assert_total`). -/
def coverageMatrix {State Event : Type} [DecidableEq State] [DecidableEq Event]
    (states : List State) (alphabet : List Event)
    (ts : List (TransitionRec State Event)) : List (State × Event × Coverage State) :=
  states.flatMap fun s => alphabet.map fun e => (s, e, coverage ts s e)

/-- A state is reachable from `s₀` when it is initial or some firing step
lands in it (`check.rs::reachable_from`, guards ignored exactly there). -/
inductive Reachable {State Event : Type} [DecidableEq State] [DecidableEq Event]
    (ts : List (TransitionRec State Event)) (initial : State) : State → Prop where
  | init : Reachable ts initial initial
  | step : ∀ {s t : State} {e : Event} {p : Payload} {label : Option String},
      Reachable ts initial s →
      transitionStep ts s e p = StepResult.fired t label →
      Reachable ts initial t

/-! ## Generic facts about `transitionStep` (proved once, used by every machine) -/

/-- A member of a filtered list is a member of the source list. -/
theorem mem_of_mem_filter {α : Type} {p : α → Bool} {l : List α} {x : α}
    (h : x ∈ l.filter p) : x ∈ l :=
  (List.mem_filter.mp h).1

/-- The definitional unfolding of `transitionStep` (kept as a separate lemma so
the proofs never re-elaborate the `let`/match structure). -/
theorem transitionStep_unfold {State Event : Type} [DecidableEq State]
    [DecidableEq Event] (ts : List (TransitionRec State Event)) (s : State) (e : Event)
    (p : Payload) :
    transitionStep ts s e p =
      match enabledCandidates ts s e p with
      | [] => StepResult.noOp (noOpReason ts s e)
      | c :: _ => StepResult.fired c.dst c.label :=
    rfl

/-- Every state a `transitionStep` fires into is the target of a candidate of
that cell (first-match-wins over the enabled candidates). -/
theorem fired_target_is_candidate {State Event : Type} [DecidableEq State]
    [DecidableEq Event] (ts : List (TransitionRec State Event)) (s : State) (e : Event)
    (p : Payload) {t : State} {label : Option String}
    (h : transitionStep ts s e p = StepResult.fired t label) :
    ∃ c ∈ candidates ts s e, t = c.dst := by
  rw [transitionStep_unfold] at h
  generalize hs : enabledCandidates ts s e p = xs at h
  cases xs with
  | nil => cases h
  | cons c rest =>
    injection h with hdst _
    refine ⟨c, ?_, hdst.symm⟩
    have hmem : c ∈ enabledCandidates ts s e p := by
      rw [hs]
      simp
    exact mem_of_mem_filter hmem

/-- **Total transitions, generically.** Every `(state, event, payload)` triple
is decided: either a candidate edge fires, or the call is a well-defined
no-op. This is the engine's totality statement (`transition.rs` returns an
outcome, never an error, on the declared grid), instantiated per machine by
the generated models. -/
theorem transition_decided {State Event : Type} [DecidableEq State] [DecidableEq Event]
    (ts : List (TransitionRec State Event)) (s : State) (e : Event) (p : Payload) :
    (∃ t label, transitionStep ts s e p = StepResult.fired t label) ∨
      (∃ r, transitionStep ts s e p = StepResult.noOp r) := by
  rw [transitionStep_unfold]
  generalize hs : enabledCandidates ts s e p = xs
  cases xs with
  | nil => exact Or.inr ⟨_, rfl⟩
  | cons c _ => exact Or.inl ⟨c.dst, c.label, rfl⟩

/-- The fired target of a step is a target of a declared transition, hence a
declared state whenever the chart itself is well-formed. -/
theorem fired_target_declared {State Event : Type} [DecidableEq State]
    [DecidableEq Event] (ts : List (TransitionRec State Event)) (states : List State)
    (s : State) (e : Event) (p : Payload) {t : State} {label : Option String}
    (h : transitionStep ts s e p = StepResult.fired t label)
    (hAll : ∀ tr ∈ ts, states.contains tr.dst) :
    states.contains t := by
  obtain ⟨c, hc, hto⟩ := fired_target_is_candidate ts s e p h
  have hmem : c ∈ ts := mem_of_mem_filter hc
  rw [hto]
  exact hAll c hmem

end Formal
