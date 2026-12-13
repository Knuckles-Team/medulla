/-
`fq/rules_are_sound` — MEDULLA-FEDERATED-QUERY-R757.3.

**Every derived fact is a logical consequence of the premises.** The rule
soundness theorem proves that every fact the rule reasoner derives is a
logical consequence of the graph premises and the rule set: the reasoner
never derives a fact that the premises do not entail.

The consequence relation is the least fixpoint of the ground consequence
operator, given inductively as `Derives` (mutual with `BodyHolds`, which
says when one body atom holds under one binding):

* `Derives.premise` — every asserted fact is a consequence;
* `Derives.rule` — a well-formed (range-restricted) rule instance whose
  body holds under a binding derives each of its head instances. A body
  fact atom holds when its instance is a consequence; a body built-in atom
  holds when the built-in evaluates (the built-in library is the declared
  background theory: `evalBuiltin` is the SAME function the evaluator
  uses, so no evaluation semantics is assumed beyond the mirror).

The constructors carry the built-in/fact split of the language explicitly
(`swrlBuiltinName` guard), so the inductive relation and the semantic
`atomHolds` agree branch for branch.

The model-theoretic half: `isModel` says a predicate on ground atoms
contains the premises and is closed under every ground rule instance.
Then `Derives` IS a model (its constructors are exactly the closure
conditions), so every model contains it (minimality, by induction on
`Derives`), and a non-derivable atom is falsified by `Derives` itself —
the counter-model IS the least fixpoint. Hence:

    derivable ↔ true in every model

— the two readings of "logical consequence" coincide.

The engine half: every state the bounded fixpoint reaches from the
asserted premises has all its facts derivable. `addFact`'s new facts come
from a rule instance over body solutions that matched the current state
(`solveBody`'s solutions all satisfy the body — `solveBody_bodyHolds`),
so the `Derives.rule` constructor applies; MAX-merged confidences and the
raise gate never remove or alter memberships (`addFact_mem_cases`). This
mirrors `engine.rs`'s `apply_rule` + `run` exactly (see
`reasoning_language.lean`), including the step-bound exit (facts derived
so far stay in place, and they are still derivable).

SCOPE of the built-in branch: the built-in library is the declared
background theory of the rule language — `builtinFires`/`atomHolds`
dispatch through the SAME `evalBuiltin` the evaluator mirrors from
`builtins.rs`, so the semantic theorems assume no evaluation semantics
beyond that mirror. Producer built-ins (`add`/`subtract`/`multiply`/
`divide`/`stringConcat`/`stringLength`/`upperCase`/`lowerCase`) write
declared background-theory values; the differential oracle (bound tests +
the Rust binding tests) verifies the mirror on fixtures — consistent with
MEDULLA-FORMAL-VERIFICATION-R001.6 (no exactness claims for float
kernels). `filterScoped` (every built-in body atom a pure filter) is the
fragment where the FOL reading is unambiguous — the fixtures that make
no arithmetic claim are filter-scoped, and the producer fixtures verify
the oracle mirror instead.

Everything is Lean core only (no mathlib).
-/

import models.reasoning_language

namespace ReasonerModel

/-! ## Well-formedness (mirror of `check_range_restricted`) -/

/-- The variables occurring in a list of atoms. -/
def bodyVars (atoms : List Atom) : List String :=
  atoms.flatMap fun a =>
    a.args.flatMap fun t =>
      match t with
      | Term.var v => [v]
      | Term.konst _ => []

/-- The range-restriction safety check of `Rule::parse` (Prop-valued):
every head variable must appear in the body. The engine's parser refuses
the rest; the theorems below assume it for the whole program. -/
def rangeRestricted (r : Rule) : Prop :=
  ∀ h ∈ r.head, ∀ t ∈ h.args, ∀ v, t = Term.var v → v ∈ bodyVars r.body

/-! ## The built-in scope of the semantic theorem -/

/-- The FILTER built-ins: pure tests that bind nothing (mirror of the
comparison and string-test arms of `builtins.rs`). Producer built-ins are
declared background theory (module docs). -/
def filterBuiltins : List String :=
  [ "equal", "notEqual",
    "lessThan", "lessThanOrEqual", "greaterThan", "greaterThanOrEqual",
    "contains", "startsWith", "endsWith" ]

def builtinIsFilter (name : String) : Bool := filterBuiltins.contains name

/-- A program is filter-scoped when every built-in body atom is a pure
filter. The semantic theorems assume it; the differential fixtures use
producer built-ins only through the engine↔model mirror. -/
def filterScoped (program : Program) : Prop :=
  ∀ r ∈ program, ∀ b ∈ r.body, ∀ bn,
    swrlBuiltinName b.pred = some bn → builtinIsFilter bn

/-! ## The consequence relation -/

/-- A built-in atom FIRES under a binding when its evaluation succeeds —
the declared background theory of the rule language (module docs). -/
def builtinFires (b : Atom) (σ : Binding) : Prop :=
  match swrlBuiltinName b.pred with
  | none => False
  | some bn =>
    match evalBuiltin bn b.args σ with
    | none => False
    | some _ => True

mutual
  /-- `Derives premises program a`: `a` is a logical consequence of the
  asserted premises and the program — the least fixpoint of the ground
  consequence operator. `BodyHolds` (below) says when one body atom holds
  under one binding; the built-in/fact split mirrors `solveBody`'s
  dispatch exactly. Constructor arguments are unbundled (mutual
  inductives forbid nested inductive parameters over locals). -/
  inductive Derives (premises : List GFact) (program : Program) : GAtom → Prop where
    | premise {a : GAtom} (h : a ∈ premises.map factKey) : Derives premises program a
    | rule {a : GAtom} {r : Rule} {σ : Binding}
        (hwf : rangeRestricted r) (hr : r ∈ program)
        (hbody : ∀ b ∈ r.body, BodyHolds premises program b σ)
        (h : Atom) (hmem : h ∈ r.head) (hpred : h.pred = a.pred)
        (hinst : instantiateHead h σ = some a.args) :
        Derives premises program a
    | rename {a : GAtom} {q : String}
        (h : Derives premises program ⟨q, a.args⟩)
        (hm : predMatches a.pred q) :
        Derives premises program a

  /-- One body atom holds under a binding: a fact atom's instance is a
  consequence, or a built-in atom fires. -/
  inductive BodyHolds (premises : List GFact) (program : Program) : Atom → Binding → Prop where
    | fact {b : Atom} {σ : Binding}
        (hnb : swrlBuiltinName b.pred = none)
        (args : List String)
        (hinst : instantiateHead b σ = some args)
        (h : Derives premises program ⟨b.pred, args⟩) :
        BodyHolds premises program b σ
    | builtin {b : Atom} {σ : Binding}
        (n : String)
        (hbn : swrlBuiltinName b.pred = some n)
        (h : builtinFires b σ) :
        BodyHolds premises program b σ
end

/-- Every body atom holds under `σ` (the conjunction of the body). -/
def bodyHoldsList (premises : List GFact) (program : Program) (atoms : List Atom)
    (σ : Binding) : Prop :=
  ∀ b ∈ atoms, BodyHolds premises program b σ

/-! ## The model-theoretic semantics -/

/-- One body atom holds under a candidate model `M` and binding `σ`: a
fact atom's instance is in `M`; a built-in atom fires (background
theory). Branch-for-branch the mirror of `BodyHolds`. -/
def atomHolds (M : GAtom → Prop) (σ : Binding) (b : Atom) : Prop :=
  match swrlBuiltinName b.pred with
  | some _ => builtinFires b σ
  | none => ∃ args, instantiateHead b σ = some args ∧ M ⟨b.pred, args⟩

/-- One head atom holds under `M` and `σ`: when the instance exists, it is
in `M` (an uninstantiable head derives nothing and demands nothing — the
engine's safety net behind the range-restriction check). -/
def headHolds (M : GAtom → Prop) (σ : Binding) (h : Atom) : Prop :=
  match instantiateHead h σ with
  | none => True
  | some args => M ⟨h.pred, args⟩

/-- A rule is satisfied by `M`: for EVERY ground binding, body truth
implies head truth. -/
def ruleSatisfied (M : GAtom → Prop) (r : Rule) : Prop :=
  ∀ σ : Binding, (∀ b ∈ r.body, atomHolds M σ b) → ∀ h ∈ r.head, headHolds M σ h

/-- `M` is a model of the premises and the program: it contains every
asserted fact, satisfies every rule at every ground binding, and is
closed under predicate identification (`predMatches` identifies a rule's
bare predicate with an IRI fact predicate sharing its local name). -/
def isModel (premises : List GFact) (program : Program) (M : GAtom → Prop) : Prop :=
  (∀ f ∈ premises, M (factKey f))
    ∧ (∀ r ∈ program, ruleSatisfied M r)
    ∧ (∀ {p q : String} {args : List String},
        predMatches p q → M ⟨q, args⟩ → M ⟨p, args⟩)

/-! ## Bridge: `atomHolds` under `Derives` IS `BodyHolds` -/

/-- The two dispatches agree: a body atom that `atomHolds` under
`Derives` satisfies `BodyHolds` (and vice versa — `derives_is_model`
below is the model side of the same coin). -/
theorem atomHolds_imp_bodyHolds {premises : List GFact} {program : Program}
    {b : Atom} {σ : Binding}
    (h : atomHolds (Derives premises program) σ b) :
    BodyHolds premises program b σ := by
  cases hbn : swrlBuiltinName b.pred with
  | none =>
    simp only [atomHolds, hbn] at h
    cases h with
    | intro args hrest =>
      cases hrest with
      | intro hinst hD => exact BodyHolds.fact hbn args hinst hD
  | some n =>
    simp only [atomHolds, hbn] at h
    exact BodyHolds.builtin n hbn h

/-! ## Derives is a model -/

theorem derives_is_model (premises : List GFact) (program : Program)
    (hwfP : ∀ r ∈ program, rangeRestricted r) :
    isModel premises program (Derives premises program) := by
  refine ⟨fun f hf => Derives.premise (List.mem_map.mpr ⟨f, hf, rfl⟩), ?_, ?_⟩
  · intro r hr σ hb h hmem
    have hbHolds : ∀ b ∈ r.body, BodyHolds premises program b σ :=
      fun b hbmem => atomHolds_imp_bodyHolds (hb b hbmem)
    simp only [headHolds]
    generalize hInst : instantiateHead h σ = argsOpt
    cases argsOpt with
    | none => exact trivial
    | some args => exact Derives.rule (hwfP r hr) hr hbHolds h hmem rfl hInst
  · intro p q args hpm hq
    exact Derives.rename hq hpm


/-! ## Binding agreement (the stability backbone) -/

/-- The Bool/string bridge: `(x == y) = decide (x = y)`. -/
theorem stringBeq_decide (x y : String) : (x == y) = decide (x = y) := rfl

/-- String equality is symmetric through `==`. -/
theorem stringBeq_comm (x y : String) : (x == y) = (y == x) := by
  by_cases h : x = y
  · subst h
    rfl
  · have h1 : (x == y) = false := by
      rw [stringBeq_decide]
      cases hdec : decide (x = y) with
      | true => exact absurd (of_decide_eq_true hdec) h
      | false => rfl
    have h2 : (y == x) = false := by
      rw [stringBeq_decide]
      cases hdec : decide (y = x) with
      | true => exact absurd (of_decide_eq_true hdec) (fun h' => h (h'.symm))
      | false => rfl
    rw [h1, h2]

/-- `x == x = true`. -/
theorem stringBeq_self (x : String) : (x == x) = true := by
  rw [stringBeq_decide, decide_eq_true_iff]

/-- `x == y = true` from `x = y`. -/
theorem stringBeq_of_eq {x y : String} (h : x = y) : (x == y) = true := by
  rw [stringBeq_decide, decide_eq_true_iff]
  exact h

/-- `find?` through a filter that removes only entries the predicate would
never select. -/
theorem find?_filter_of_false {α : Type} (l : List α) (p q : α → Bool)
    (h : ∀ a ∈ l, p a = false → q a = false) :
    (l.filter p).find? q = l.find? q := by
  induction l with
  | nil => rfl
  | cons a as ih =>
    cases hpa : p a with
    | true =>
      cases hqa : q a with
      | true =>
        have hfilter : (a :: as).filter p = a :: as.filter p :=
          List.filter_cons_of_pos hpa
        have h1 : List.find? q (a :: as.filter p) = some a := by
          rw [List.find?_cons, hqa]
        have h2 : List.find? q (a :: as) = some a := by
          rw [List.find?_cons, hqa]
        rw [hfilter, h1, h2]
      | false =>
        have hfilter : (a :: as).filter p = a :: as.filter p :=
          List.filter_cons_of_pos hpa
        have h1 : List.find? q (a :: as.filter p) = List.find? q (as.filter p) := by
          rw [List.find?_cons, hqa]
        have h2 : List.find? q (a :: as) = List.find? q as := by
          rw [List.find?_cons, hqa]
        rw [hfilter, h1, h2]
        exact ih (fun b hb hpb => h b (List.mem_cons.mpr (Or.inr hb)) hpb)
    | false =>
      have hqa : q a = false := h a (List.mem_cons.mpr (Or.inl rfl)) hpa
      have hfilter : (a :: as).filter p = as.filter p :=
        List.filter_cons_of_neg (fun hcontra => by rw [hpa] at hcontra; cases hcontra)
      have h2 : List.find? q (a :: as) = List.find? q as := by
        rw [List.find?_cons, hqa]
      rw [hfilter, h2]
      exact ih (fun b hb hpb => h b (List.mem_cons.mpr (Or.inr hb)) hpb)

/-- `lookupB` through `bindOne` for a variable that was NOT the bound one:
the old value survives (the cons head is skipped, the filter removes only
entries the lookup could never select). -/
theorem lookupB_bindOne_of_ne {bs : Binding} {x val v w : String}
    (hne : ¬((v == x) = true)) (h : lookupB bs v = some w) :
    lookupB (bindOne bs x val) v = some w := by
  have hx : (x == v) = false := by
    rw [stringBeq_comm]
    cases hbe : (v == x) with
    | true => exact absurd hbe hne
    | false => rfl
  have hfilter : (bs.filter (fun p => p.1 != x)).find? (fun p => p.1 == v) =
      bs.find? (fun p => p.1 == v) :=
    find?_filter_of_false bs (fun p => p.1 != x) (fun p => p.1 == v)
      (fun a _ hpa => by
        cases h : a.1 == x with
        | true =>
          have hae : a.1 = x := of_decide_eq_true (by rwa [stringBeq_decide] at h)
          rw [hae]
          exact hx
        | false =>
          have hne' : (a.1 != x) = true := by
            have h1 : (a.1 != x) = !(a.1 == x) := rfl
            rw [h1, h]
            decide
          rw [hne'] at hpa
          cases hpa)
  have hcons : List.find? (fun p => p.1 == v) ((x, val) :: bs.filter (fun p => p.1 != x)) =
      List.find? (fun p => p.1 == v) (bs.filter (fun p => p.1 != x)) := by
    rw [List.find?_cons]
    have hbeta : ((x, val).fst == v) = (x == v) := rfl
    rw [hbeta, hx]
  show Option.map Prod.snd
      (List.find? (fun p => p.1 == v) ((x, val) :: bs.filter (fun p => p.1 != x))) = some w
  rw [hcons, hfilter]
  have hlb : lookupB bs v =
      Option.map Prod.snd (bs.find? (fun p => p.1 == v)) := rfl
  rw [hlb] at h
  exact h

/-- `bindArg` never changes an existing binding. -/
theorem bindArg_preserved (arg : Term) (val : String) (bs bs' : Binding)
    (h : bindArg arg val bs = some bs') :
    ∀ v w, lookupB bs v = some w → lookupB bs' v = some w := by
  intro v w hw
  cases arg with
  | konst c =>
    by_cases hc : (c == val) = true
    · simp only [bindArg, hc] at h
      have hbs : bs = bs' := by simpa using h
      subst hbs
      exact hw
    · simp only [bindArg, hc] at h
      cases h
  | var x =>
    cases hlx : lookupB bs x with
    | some b =>
      by_cases hb : (b == val) = true
      · simp only [bindArg, hlx, hb] at h
        have hbs : bs = bs' := by simpa using h
        subst hbs
        exact hw
      · simp only [bindArg, hlx, hb] at h
        cases h
    | none =>
      simp only [bindArg, hlx] at h
      have hbs : bindOne bs x val = bs' := by simpa using h
      subst hbs
      by_cases hvx : (v == x) = true
      · have hvxeq : v = x := of_decide_eq_true (by rwa [stringBeq_decide] at hvx)
        rw [hvxeq] at hw
        rw [hlx] at hw
        cases hw
      · exact lookupB_bindOne_of_ne hvx hw

/-- `bindArg` on a const: the value equals the tuple value, the binding is
unchanged. -/
theorem bindArg_konst {c t : String} {bs bs1 : Binding}
    (h : bindArg (Term.konst c) t bs = some bs1) : c = t ∧ bs1 = bs := by
  have hbe : (c == t) = true := by
    have := h
    simp only [bindArg] at this
    by_cases hbe' : (c == t) = true
    · exact hbe'
    · simp only [hbe'] at this
      cases this
  have hbs : bs1 = bs := by
    have := h
    simp only [bindArg, hbe] at this
    simpa using this.symm
  exact ⟨of_decide_eq_true (by rwa [stringBeq_decide] at hbe), hbs⟩

/-- `bindArg` on a var with an existing binding: the values agree, the
binding is unchanged. -/
theorem bindArg_var_eq {x t : String} {bs bs1 : Binding}
    (h : bindArg (Term.var x) t bs = some bs1) (b : String)
    (hlx : lookupB bs x = some b) : b = t ∧ bs1 = bs := by
  have hbe : (b == t) = true := by
    have := h
    simp only [bindArg, hlx] at this
    by_cases hbe' : (b == t) = true
    · exact hbe'
    · simp only [hbe'] at this
      cases this
  have hbs : bs1 = bs := by
    have := h
    simp only [bindArg, hlx, hbe] at this
    simpa using this.symm
  exact ⟨of_decide_eq_true (by rwa [stringBeq_decide] at hbe), hbs⟩

/-- `bindArg` on a var with no binding: it binds the var to the tuple
value. -/
theorem bindArg_var_none {x t : String} {bs bs1 : Binding}
    (h : bindArg (Term.var x) t bs = some bs1)
    (hlx : lookupB bs x = none) :
    bs1 = bindOne bs x t ∧ lookupB bs1 x = some t := by
  have hbs : bs1 = bindOne bs x t := by
    have := h
    simp only [bindArg, hlx] at this
    simpa using this.symm
  constructor
  · exact hbs
  · subst hbs
    have hx : (x == x) = true := stringBeq_self x
    show Option.map Prod.snd
        (List.find? (fun p => p.1 == x) ((x, t) :: bs.filter (fun p => p.1 != x))) = some t
    rw [List.find?_cons]
    have hbeta : ((x, t).fst == x) = (x == x) := rfl
    rw [hbeta, hx]
    rfl

/-- `bindArgs` preserves every existing binding. -/
theorem bindArgs_preserved (as : List Term) :
    ∀ ts bs bs', bindArgs as ts bs = some bs' →
      ∀ v w, lookupB bs v = some w → lookupB bs' v = some w := by
  induction as with
  | nil =>
    intro ts bs bs' h v w hw
    cases ts with
    | nil =>
      have hbs : bs = bs' := by
        have := h
        simp only [bindArgs] at this
        simpa using this
      subst hbs
      exact hw
    | cons t ts' =>
      simp only [bindArgs] at h
      cases h
  | cons a as' ih =>
    intro ts bs bs' h v w hw
    cases ts with
    | nil =>
      simp only [bindArgs] at h
      cases h
    | cons t ts' =>
      simp only [bindArgs] at h
      cases hba : bindArg a t bs with
      | none =>
        simp only [hba] at h
        cases h
      | some bs1 =>
        simp only [hba] at h
        have hp1 : ∀ x' y, lookupB bs x' = some y → lookupB bs1 x' = some y :=
          bindArg_preserved a t bs bs1 hba
        exact ih ts' bs1 bs' h v w (hp1 v w hw)

/-- `bindArgs` instantiates exactly: under the resulting binding, every
argument resolves to its tuple value. -/
theorem bindArgs_instantiate (as : List Term) :
    ∀ ts bs bs', bindArgs as ts bs = some bs' → instantiateArgs as bs' = some ts := by
  induction as with
  | nil =>
    intro ts bs bs' h
    cases ts with
    | nil =>
      have hbs : bs = bs' := by
        have := h
        simp only [bindArgs] at this
        simpa using this
      subst hbs
      rfl
    | cons t ts' =>
      simp only [bindArgs] at h
      cases h
  | cons a as' ih =>
    intro ts bs bs' h
    cases ts with
    | nil =>
      simp only [bindArgs] at h
      cases h
    | cons t ts' =>
      simp only [bindArgs] at h
      cases hba : bindArg a t bs with
      | none =>
        simp only [hba] at h
        cases h
      | some bs1 =>
        simp only [hba] at h
        have hinst : instantiateArgs as' bs' = some ts' := ih ts' bs1 bs' h
        cases a with
        | konst c =>
          have hck := bindArg_konst hba
          show instantiateArgs (Term.konst c :: as') bs' = some (t :: ts')
          simp only [instantiateArgs, hinst, hck.1]
          rfl
        | var x =>
          show instantiateArgs (Term.var x :: as') bs' = some (t :: ts')
          cases hlx : lookupB bs x with
          | some b =>
            have hvc := bindArg_var_eq hba b hlx
            have hp : lookupB bs' x = some b := by
              have h' : bindArgs as' ts' bs = some bs' := by
                rw [← hvc.2]
                exact h
              exact bindArgs_preserved as' ts' bs bs' h' x b hlx
            simp only [instantiateArgs, hp, hinst, hvc.1]
            rfl
          | none =>
            have hnc := bindArg_var_none hba hlx
            have hp : lookupB bs' x = some t :=
              bindArgs_preserved as' ts' bs1 bs' h x t hnc.2
            simp only [instantiateArgs, hp, hinst]
            rfl

/-- `instantiateArgs` is stable under binding extension: if `σ` preserves
every binding of `bs`, the same instantiation succeeds. -/
theorem instantiateArgs_agree (ts : List Term) (bs σ : Binding)
    (hagree : ∀ v w, lookupB bs v = some w → lookupB σ v = some w) :
    ∀ xs, instantiateArgs ts bs = some xs → instantiateArgs ts σ = some xs := by
  induction ts with
  | nil =>
    intro xs h
    have h0 : instantiateArgs [] bs = some ([] : List String) := rfl
    have hsome : some ([] : List String) = some xs := by rw [← h0]; exact h
    simp at hsome
    subst hsome
    rfl
  | cons t rest ih =>
    intro xs h
    cases t with
    | konst c =>
      simp only [instantiateArgs] at h
      cases hrs : instantiateArgs rest bs with
      | none =>
        simp only [hrs] at h
        cases h
      | some rs =>
        have hrsσ : instantiateArgs rest σ = some rs := ih rs hrs
        have hxs : xs = c :: rs := by simpa [hrs] using h.symm
        simp only [instantiateArgs, hrsσ, hxs]
        rfl
    | var v =>
      simp only [instantiateArgs] at h
      revert h
      generalize hlv : lookupB bs v = lvo
      cases lvo with
      | none =>
        intro h
        dsimp at h
        cases h
      | some val =>
        intro h
        dsimp at h
        have hlvσ : lookupB σ v = some val := hagree v val hlv
        cases hrs : instantiateArgs rest bs with
        | none =>
          simp only [hrs] at h
          cases h
        | some rs =>
          simp only [hrs] at h
          have hxs : xs = val :: rs := by simpa using h.symm
          have hrsσ : instantiateArgs rest σ = some rs := ih rs hrs
          have hgoal : instantiateArgs (Term.var v :: rest) σ =
              Option.map (fun x => val :: x) (instantiateArgs rest σ) := by
            simp only [instantiateArgs, hlvσ]
          rw [hgoal, hrsσ, hxs]
          rfl

/-- A matched tuple instantiates the atom exactly under the binding
`bindTuple` produced. -/
theorem bindTuple_inst (atom : Atom) (f : GFact) (bs bs' : Binding)
    (h : bindTuple atom f bs = some bs') :
    instantiateHead atom bs' = some f.args := by
  simp only [instantiateHead]
  by_cases hlen : (f.args.length != atom.args.length) = true
  · simp only [bindTuple, hlen] at h
    cases h
  · simp only [bindTuple, hlen] at h
    exact bindArgs_instantiate atom.args f.args bs bs' h

/-- ... and under any binding that preserves it. -/
theorem bindTuple_inst_agree (atom : Atom) (f : GFact) (bs bs' σ : Binding)
    (h : bindTuple atom f bs = some bs')
    (hagree : ∀ v w, lookupB bs' v = some w → lookupB σ v = some w) :
    instantiateHead atom σ = some f.args :=
  instantiateArgs_agree atom.args bs' σ hagree f.args
    (bindTuple_inst atom f bs bs' h)

/-! ## Section F: filter built-ins emit no bindings

A filter built-in (`equal`, `notEqual`, the four order comparisons, the
three string tests) never binds: it either fires with an empty binding
extension or fails. This is what makes the evaluator's fact-atom join
independent of the built-in dispatch, and it is mirrored by the
differential oracle. -/

/-- An `if` on a `Bool` condition whose `some` branch is `[]`: the
hypothesis forces the taken branch, hence `extra = []`. -/
theorem iteBool_nil {c : Bool} {extra : List (String × String)}
    (h : (if c = true then some ([] : List (String × String)) else none) = some extra) :
    extra = [] := by
  cases c with
  | true =>
    simp at h
    exact h
  | false =>
    simp at h

/-- The same for a `Prop` condition. -/
theorem iteProp_nil {P : Prop} [Decidable P] {extra : List (String × String)}
    (h : (if P then some ([] : List (String × String)) else none) = some extra) :
    extra = [] := by
  by_cases hP : P
  · simp only [hP] at h
    simp at h
    exact h
  · simp only [hP] at h
    simp at h

/-- `builtinIsFilter` is exactly the nine filter names. -/
theorem filterBuiltins_cases {name : String} (h : builtinIsFilter name) :
    name = "equal" ∨ name = "notEqual" ∨ name = "lessThan" ∨ name = "lessThanOrEqual"
      ∨ name = "greaterThan" ∨ name = "greaterThanOrEqual" ∨ name = "contains"
      ∨ name = "startsWith" ∨ name = "endsWith" := by
  simp (config := {decide := true}) only [builtinIsFilter, filterBuiltins,
    List.contains_cons, List.contains_nil, Bool.or_eq_true, stringBeq_decide,
    decide_eq_true_iff, or_false] at h
  exact h

/-- `equal` emits nothing. -/
theorem equalEmpty {args : List Term} {bs : Binding} {extra : List (String × String)}
    (h : evalBuiltin "equal" args bs = some extra) : extra = [] := by
  simp only [evalBuiltin] at h
  cases hv0 : valOf args bs 0 with
  | none => simp only [hv0] at h; cases h
  | some a =>
    cases hv1 : valOf args bs 1 with
    | none => simp only [hv0, hv1] at h; cases h
    | some b =>
      simp only [hv0, hv1] at h
      exact iteBool_nil h

/-- `notEqual` emits nothing. -/
theorem notEqualEmpty {args : List Term} {bs : Binding} {extra : List (String × String)}
    (h : evalBuiltin "notEqual" args bs = some extra) : extra = [] := by
  simp only [evalBuiltin] at h
  cases hv0 : valOf args bs 0 with
  | none => simp only [hv0] at h; cases h
  | some a =>
    cases hv1 : valOf args bs 1 with
    | none => simp only [hv0, hv1] at h; cases h
    | some b =>
      simp only [hv0, hv1] at h
      exact iteBool_nil h

/-- The four order comparisons emit nothing. -/
theorem orderEmpty {name : String}
    (hn : name = "lessThan" ∨ name = "lessThanOrEqual" ∨ name = "greaterThan"
      ∨ name = "greaterThanOrEqual")
    {args : List Term} {bs : Binding} {extra : List (String × String)}
    (h : evalBuiltin name args bs = some extra) : extra = [] := by
  cases hn with
  | inl hlt =>
    subst hlt
    simp only [evalBuiltin] at h
    cases hn0 : numOf args bs 0 with
    | none => simp only [hn0] at h; cases h
    | some a =>
      cases hn1 : numOf args bs 1 with
      | none => simp only [hn0, hn1] at h; cases h
      | some b =>
        simp only [hn0, hn1] at h
        exact iteProp_nil h
  | inr hc =>
    cases hc with
    | inl hlte =>
      subst hlte
      simp only [evalBuiltin] at h
      cases hn0 : numOf args bs 0 with
      | none => simp only [hn0] at h; cases h
      | some a =>
        cases hn1 : numOf args bs 1 with
        | none => simp only [hn0, hn1] at h; cases h
        | some b =>
          simp only [hn0, hn1] at h
          exact iteProp_nil h
    | inr hc =>
      cases hc with
      | inl hgt =>
        subst hgt
        simp only [evalBuiltin] at h
        cases hn0 : numOf args bs 0 with
        | none => simp only [hn0] at h; cases h
        | some a =>
          cases hn1 : numOf args bs 1 with
          | none => simp only [hn0, hn1] at h; cases h
          | some b =>
            simp only [hn0, hn1] at h
            exact iteProp_nil h
      | inr hgte =>
        subst hgte
        simp only [evalBuiltin] at h
        cases hn0 : numOf args bs 0 with
        | none => simp only [hn0] at h; cases h
        | some a =>
          cases hn1 : numOf args bs 1 with
          | none => simp only [hn0, hn1] at h; cases h
          | some b =>
            simp only [hn0, hn1] at h
            exact iteProp_nil h

/-- The three string tests emit nothing. -/
theorem strTestEmpty {name : String}
    (hn : name = "contains" ∨ name = "startsWith" ∨ name = "endsWith")
    {args : List Term} {bs : Binding} {extra : List (String × String)}
    (h : evalBuiltin name args bs = some extra) : extra = [] := by
  cases hn with
  | inl hc =>
    subst hc
    simp only [evalBuiltin] at h
    cases hv0 : valOf args bs 0 with
    | none => simp only [hv0] at h; cases h
    | some a =>
      cases hv1 : valOf args bs 1 with
      | none => simp only [hv0, hv1] at h; cases h
      | some b =>
        simp only [hv0, hv1] at h
        exact iteBool_nil h
  | inr hc =>
    cases hc with
    | inl hs =>
      subst hs
      simp only [evalBuiltin] at h
      cases hv0 : valOf args bs 0 with
      | none => simp only [hv0] at h; cases h
      | some a =>
        cases hv1 : valOf args bs 1 with
        | none => simp only [hv0, hv1] at h; cases h
        | some b =>
          simp only [hv0, hv1] at h
          exact iteBool_nil h
    | inr he =>
      subst he
      simp only [evalBuiltin] at h
      cases hv0 : valOf args bs 0 with
      | none => simp only [hv0] at h; cases h
      | some a =>
        cases hv1 : valOf args bs 1 with
        | none => simp only [hv0, hv1] at h; cases h
        | some b =>
          simp only [hv0, hv1] at h
          exact iteBool_nil h

/-- Every filter built-in, when it fires, emits the empty binding
extension. -/
theorem filter_emits_empty {name : String} {args : List Term} {bs : Binding}
    {extra : List (String × String)}
    (hf : builtinIsFilter name) (h : evalBuiltin name args bs = some extra) :
    extra = [] := by
  have hcases := filterBuiltins_cases hf
  cases hcases with
  | inl he => subst he; exact equalEmpty h
  | inr hc =>
    cases hc with
    | inl hne => subst hne; exact notEqualEmpty h
    | inr hc =>
      cases hc with
      | inl hlt => subst hlt; exact orderEmpty (Or.inl rfl) h
      | inr hc =>
        cases hc with
        | inl hlte => subst hlte; exact orderEmpty (Or.inr (Or.inl rfl)) h
        | inr hc =>
          cases hc with
          | inl hgt => subst hgt; exact orderEmpty (Or.inr (Or.inr (Or.inl rfl))) h
          | inr hc =>
            cases hc with
            | inl hgte => subst hgte; exact orderEmpty (Or.inr (Or.inr (Or.inr rfl))) h
            | inr hc =>
              cases hc with
              | inl hc2 => subst hc2; exact strTestEmpty (Or.inl rfl) h
              | inr hc =>
                cases hc with
                | inl hs => subst hs; exact strTestEmpty (Or.inr (Or.inl rfl)) h
                | inr he => subst he; exact strTestEmpty (Or.inr (Or.inr rfl)) h

/-! ## Section F2: filters are binding-independent once they fired

A filter that fired under a binding fires with the same (empty) result
under any binding that extends it: every value the filter reads was
already resolved under the smaller binding, and extension preserves it.
This is what lets the body-join induction carry `BodyHolds` all the way
to the final solution binding. -/

/-- An argument value resolved under `bs` resolves to the same value
under any extending binding. -/
theorem valOf_agree_of_isSome (args : List Term) (bs σ : Binding)
    (hext : ∀ v w, lookupB bs v = some w → lookupB σ v = some w)
    (i : Nat) (w : String) (h : valOf args bs i = some w) :
    valOf args σ i = some w := by
  simp only [valOf] at h ⊢
  generalize hlg : listGet args i = tOpt
  cases tOpt with
  | none =>
    simp only [hlg] at h
    cases h
  | some t =>
    cases t with
    | konst c =>
      simp only [hlg] at h
      exact h
    | var v =>
      simp only [hlg] at h
      exact hext v w h

/-- A numeric argument value resolved under `bs` resolves to the same
value under any extending binding. -/
theorem numOf_agree_of_isSome (args : List Term) (bs σ : Binding)
    (hext : ∀ v w, lookupB bs v = some w → lookupB σ v = some w)
    (i : Nat) (v : Rat) (h : numOf args bs i = some v) :
    numOf args σ i = some v := by
  have hnum : numOf args bs i = valOf args bs i >>= parseNum := rfl
  rw [hnum] at h
  cases hvs : valOf args bs i with
  | none =>
    simp only [hvs] at h
    cases h
  | some s =>
    simp only [hvs] at h
    have hval : valOf args σ i = some s :=
      valOf_agree_of_isSome args bs σ hext i s hvs
    have hgoal : numOf args σ i = parseNum s := by
      simp only [numOf, hval]
      rfl
    rw [hgoal]
    exact h

/-- A filter built-in that fires under `bs` fires under any extending
binding, with the same empty result. -/
theorem evalBuiltin_agree {name : String} {args : List Term} {bs σ : Binding}
    (hfilter : builtinIsFilter name)
    (hext : ∀ v w, lookupB bs v = some w → lookupB σ v = some w)
    {extra : List (String × String)}
    (h : evalBuiltin name args bs = some extra) :
    evalBuiltin name args σ = some extra := by
  have hcases := filterBuiltins_cases hfilter
  cases hcases with
  | inl he =>
    subst he
    simp only [evalBuiltin] at h ⊢
    cases hv0 : valOf args bs 0 with
    | none => simp only [hv0] at h; cases h
    | some a =>
      cases hv1 : valOf args bs 1 with
      | none => simp only [hv0, hv1] at h; cases h
      | some b =>
        simp only [hv0, hv1] at h
        have ha : valOf args σ 0 = some a :=
          valOf_agree_of_isSome args bs σ hext 0 a hv0
        have hb : valOf args σ 1 = some b :=
          valOf_agree_of_isSome args bs σ hext 1 b hv1
        simp only [ha, hb]
        exact h
  | inr hc =>
    cases hc with
    | inl hne =>
      subst hne
      simp only [evalBuiltin] at h ⊢
      cases hv0 : valOf args bs 0 with
      | none => simp only [hv0] at h; cases h
      | some a =>
        cases hv1 : valOf args bs 1 with
        | none => simp only [hv0, hv1] at h; cases h
        | some b =>
          simp only [hv0, hv1] at h
          have ha : valOf args σ 0 = some a :=
            valOf_agree_of_isSome args bs σ hext 0 a hv0
          have hb : valOf args σ 1 = some b :=
            valOf_agree_of_isSome args bs σ hext 1 b hv1
          simp only [ha, hb]
          exact h
    | inr hc =>
      cases hc with
      | inl hlt =>
        subst hlt
        simp only [evalBuiltin] at h ⊢
        cases hn0 : numOf args bs 0 with
        | none => simp only [hn0] at h; cases h
        | some a =>
          cases hn1 : numOf args bs 1 with
          | none => simp only [hn0, hn1] at h; cases h
          | some b =>
            simp only [hn0, hn1] at h
            have ha : numOf args σ 0 = some a :=
              numOf_agree_of_isSome args bs σ hext 0 a hn0
            have hb : numOf args σ 1 = some b :=
              numOf_agree_of_isSome args bs σ hext 1 b hn1
            simp only [ha, hb]
            exact h
      | inr hc =>
        cases hc with
        | inl hlte =>
          subst hlte
          simp only [evalBuiltin] at h ⊢
          cases hn0 : numOf args bs 0 with
          | none => simp only [hn0] at h; cases h
          | some a =>
            cases hn1 : numOf args bs 1 with
            | none => simp only [hn0, hn1] at h; cases h
            | some b =>
              simp only [hn0, hn1] at h
              have ha : numOf args σ 0 = some a :=
                numOf_agree_of_isSome args bs σ hext 0 a hn0
              have hb : numOf args σ 1 = some b :=
                numOf_agree_of_isSome args bs σ hext 1 b hn1
              simp only [ha, hb]
              exact h
        | inr hc =>
          cases hc with
          | inl hgt =>
            subst hgt
            simp only [evalBuiltin] at h ⊢
            cases hn0 : numOf args bs 0 with
            | none => simp only [hn0] at h; cases h
            | some a =>
              cases hn1 : numOf args bs 1 with
              | none => simp only [hn0, hn1] at h; cases h
              | some b =>
                simp only [hn0, hn1] at h
                have ha : numOf args σ 0 = some a :=
                  numOf_agree_of_isSome args bs σ hext 0 a hn0
                have hb : numOf args σ 1 = some b :=
                  numOf_agree_of_isSome args bs σ hext 1 b hn1
                simp only [ha, hb]
                exact h
          | inr hc =>
            cases hc with
            | inl hgte =>
              subst hgte
              simp only [evalBuiltin] at h ⊢
              cases hn0 : numOf args bs 0 with
              | none => simp only [hn0] at h; cases h
              | some a =>
                cases hn1 : numOf args bs 1 with
                | none => simp only [hn0, hn1] at h; cases h
                | some b =>
                  simp only [hn0, hn1] at h
                  have ha : numOf args σ 0 = some a :=
                    numOf_agree_of_isSome args bs σ hext 0 a hn0
                  have hb : numOf args σ 1 = some b :=
                    numOf_agree_of_isSome args bs σ hext 1 b hn1
                  simp only [ha, hb]
                  exact h
            | inr hc =>
              cases hc with
              | inl hco =>
                subst hco
                simp only [evalBuiltin] at h ⊢
                cases hv0 : valOf args bs 0 with
                | none => simp only [hv0] at h; cases h
                | some a =>
                  cases hv1 : valOf args bs 1 with
                  | none => simp only [hv0, hv1] at h; cases h
                  | some b =>
                    simp only [hv0, hv1] at h
                    have ha : valOf args σ 0 = some a :=
                      valOf_agree_of_isSome args bs σ hext 0 a hv0
                    have hb : valOf args σ 1 = some b :=
                      valOf_agree_of_isSome args bs σ hext 1 b hv1
                    simp only [ha, hb]
                    exact h
              | inr hc =>
                cases hc with
                | inl hsw =>
                  subst hsw
                  simp only [evalBuiltin] at h ⊢
                  cases hv0 : valOf args bs 0 with
                  | none => simp only [hv0] at h; cases h
                  | some a =>
                    cases hv1 : valOf args bs 1 with
                    | none => simp only [hv0, hv1] at h; cases h
                    | some b =>
                      simp only [hv0, hv1] at h
                      have ha : valOf args σ 0 = some a :=
                        valOf_agree_of_isSome args bs σ hext 0 a hv0
                      have hb : valOf args σ 1 = some b :=
                        valOf_agree_of_isSome args bs σ hext 1 b hv1
                      simp only [ha, hb]
                      exact h
                | inr he2 =>
                  subst he2
                  simp only [evalBuiltin] at h ⊢
                  cases hv0 : valOf args bs 0 with
                  | none => simp only [hv0] at h; cases h
                  | some a =>
                    cases hv1 : valOf args bs 1 with
                    | none => simp only [hv0, hv1] at h; cases h
                    | some b =>
                      simp only [hv0, hv1] at h
                      have ha : valOf args σ 0 = some a :=
                        valOf_agree_of_isSome args bs σ hext 0 a hv0
                      have hb : valOf args σ 1 = some b :=
                        valOf_agree_of_isSome args bs σ hext 1 b hv1
                      simp only [ha, hb]
                      exact h

/-! ## Section G: the body join is sound

Every solution the evaluator's body walk produces satisfies the body at
its FINAL binding: its binding instantiates every fact atom to a
consequence (via `bindTuple`'s matching, `bindTuple_inst_agree`, and
`Derives.rename` for predicate identification), and fires every built-in
atom (the built-in dispatch is the declared background theory; filters
are binding-independent once fired, section F2). The binding only grows
along the descent (`bindArgs_preserved`), which is exactly the extension
hypothesis the induction carries. -/

theorem solveBody_solutions {premises : List GFact} {program : Program} :
    ∀ (body : List Atom),
      (∀ b ∈ body, ∀ bn, swrlBuiltinName b.pred = some bn → builtinIsFilter bn) →
      ∀ (base : List GFact) (bs : Binding) (conf : Rat) (s : Solution),
        (∀ f ∈ base, Derives premises program (factKey f)) →
        s ∈ solveBody body base bs conf →
        (∀ v w, lookupB bs v = some w → lookupB s.binding v = some w)
          ∧ bodyHoldsList premises program body s.binding := by
  intro body
  induction body with
  | nil =>
    intro hscopeNil base bs conf s hbase hs
    simp only [solveBody] at hs
    have hs' : s = ⟨bs, conf⟩ := List.mem_singleton.mp hs
    subst hs'
    exact ⟨fun v w hw => hw, fun b hb => absurd hb List.not_mem_nil⟩
  | cons a rest ih =>
    intro hscopeBody base bs conf s hbase hs
    have hscopeRest : ∀ b ∈ rest, ∀ bn,
        swrlBuiltinName b.pred = some bn → builtinIsFilter bn :=
      fun b hb => hscopeBody b (List.mem_cons.mpr (Or.inr hb))
    simp only [solveBody] at hs
    cases hbn : swrlBuiltinName a.pred with
    | some bn =>
      have hfilter : builtinIsFilter bn :=
        hscopeBody a (List.mem_cons.mpr (Or.inl rfl)) bn hbn
      cases hev : evalBuiltin bn a.args bs with
      | none =>
        simp only [hbn, hev] at hs
        cases hs
      | some extra =>
        simp only [hbn, hev] at hs
        have hext : extra = [] := filter_emits_empty hfilter hev
        subst hext
        have hres := ih hscopeRest base bs conf s hbase hs
        have hfires : builtinFires a s.binding := by
          simp only [builtinFires, hbn]
          have hag : evalBuiltin bn a.args s.binding = some [] :=
            evalBuiltin_agree hfilter hres.1 hev
          simp only [hag]
        exact ⟨hres.1, fun b hb =>
          (List.mem_cons.mp hb).elim
            (fun heq => by subst heq; exact BodyHolds.builtin bn hbn hfires)
            (fun hrest => hres.2 b hrest)⟩
    | none =>
      simp only [hbn] at hs
      simp only [solveBodyFacts] at hs
      cases List.mem_flatMap.mp hs with
      | intro f hf =>
        cases hf with
        | intro hmem hbt =>
          cases List.mem_filter.mp hmem with
          | intro hfb hpmb =>
            cases hbtv : bindTuple a f bs with
            | none =>
              simp only [hbtv] at hbt
              cases hbt
            | some bs' =>
              simp only [hbtv] at hbt
              have hres := ih hscopeRest base bs' (conf * f.conf) s hbase hbt
              have hbtargs : bindArgs a.args f.args bs = some bs' := by
                cases hlen : (f.args.length != a.args.length) with
                | true =>
                  simp only [bindTuple, hlen] at hbtv
                  cases hbtv
                | false =>
                  simp only [bindTuple, hlen] at hbtv
                  exact hbtv
              have hagree : ∀ v w, lookupB bs v = some w →
                  lookupB s.binding v = some w :=
                fun v w hw =>
                  hres.1 v w (bindArgs_preserved a.args f.args bs bs' hbtargs v w hw)
              have hinst : instantiateHead a s.binding = some f.args :=
                bindTuple_inst_agree a f bs bs' s.binding hbtv hres.1
              have hD : Derives premises program ⟨a.pred, f.args⟩ :=
                Derives.rename (hbase f hfb) hpmb
              have hB : BodyHolds premises program a s.binding :=
                BodyHolds.fact hbn f.args hinst hD
              exact ⟨hagree, fun b hb =>
                (List.mem_cons.mp hb).elim
                  (fun heq => by subst heq; exact hB)
                  (fun hrest => hres.2 b hrest)⟩

/-! ## Section H: the engine keeps every fact derivable

`StateInv premises program st` says every fact in `st.facts` is a
consequence and every atom in `st.derived` is a consequence. The
invariant is established for the seeded state (`seedState_inv`: the input
facts are premises) and preserved by every engine step: `addFact`
(new fact or MAX-merge raise — neither removes or alters a membership),
`applyHead`/`applyHeads`/`applySolutionStep`/`applySolutions`/`applyRule`
(rule instances over body solutions that satisfy the body — section G —
derive their head instances), and the round/fixpoint loops
(`applyRoundGo`/`runGo`). -/

/-- The state invariant: every stored fact and every derived atom is a
logical consequence of the premises and the program. -/
def StateInv (premises : List GFact) (program : Program) (st : FactState) : Prop :=
  (∀ f ∈ st.facts, Derives premises program (factKey f)) ∧
    (∀ a ∈ st.derived, Derives premises program a)

/-- `addFact` preserves the invariant: the new fact is derivable by
hypothesis, and the MAX-merge/raise-gate branches only alter confidences
or leave the state untouched. -/
theorem addFact_inv {premises : List GFact} {program : Program}
    (st : FactState) (pred : String) (args : List String) (conf : Rat)
    (derivedOrigin : Bool)
    (hinv : StateInv premises program st)
    (hnew : Derives premises program ⟨pred, args⟩) :
    StateInv premises program (addFact st pred args conf derivedOrigin).1 := by
  cases hff : findFact st pred args with
  | none =>
    simp only [addFact, hff]
    have hfacts : (addFactNew st pred args conf derivedOrigin).facts =
        st.facts ++ [⟨pred, args, clampConf conf⟩] := rfl
    have hderived : (addFactNew st pred args conf derivedOrigin).derived =
        if derivedOrigin then st.derived ++ [⟨pred, args⟩] else st.derived := rfl
    constructor
    · intro f hf
      rw [hfacts] at hf
      cases List.mem_append.mp hf with
      | inl hf' => exact hinv.1 f hf'
      | inr hf' =>
        have hfeq : f = ⟨pred, args, clampConf conf⟩ := List.mem_singleton.mp hf'
        subst hfeq
        exact hnew
    · intro a ha
      rw [hderived] at ha
      cases hdo : derivedOrigin with
      | true =>
        simp only [hdo] at ha
        cases List.mem_append.mp ha with
        | inl ha' => exact hinv.2 a ha'
        | inr ha' =>
          have haeq : a = ⟨pred, args⟩ := List.mem_singleton.mp ha'
          subst haeq
          exact hnew
      | false =>
        simp only [hdo] at ha
        exact hinv.2 a ha
  | some old =>
    simp only [addFact, hff]
    dsimp only [addFactRaised]
    by_cases hraise : rmax old.conf (clampConf conf) > old.conf + raiseEps
    · simp only [hraise]
      constructor
      · intro f hf
        -- hf : f ∈ st.facts.map (fun f => if ... then {f with conf} else f)
        have hfmap : ∃ g ∈ st.facts,
            (if g.pred == pred && g.args == args then
              { g with conf := rmax old.conf (clampConf conf) } else g) = f :=
          List.mem_map.mp hf
        cases hfmap with
        | intro g hg =>
          cases hg with
          | intro hgm hgf =>
            have hkey : factKey f = factKey g := by
              cases hcond : (g.pred == pred && g.args == args) with
              | true =>
                simp [hcond] at hgf
                rw [← hgf]
                rfl
              | false =>
                simp [hcond] at hgf
                rw [hgf]
            rw [hkey]
            exact hinv.1 g hgm
      · intro a ha
        exact hinv.2 a ha
    · simp only [hraise]
      exact hinv

/-- The seeded state satisfies the invariant: every input fact is a
premise consequence (MAX merges only alter confidences). -/
theorem seedState_inv (base : List GFact) (rules : Program) :
    StateInv base rules (seedState base) := by
  have hfold : ∀ (l : List GFact),
      (∀ g ∈ l, Derives base rules (factKey g)) →
      ∀ (st : FactState),
      StateInv base rules st →
      StateInv base rules
        (l.foldl (fun (st : FactState) f =>
            (addFact st f.pred f.args f.conf false).1) st) := by
    intro l
    induction l with
    | nil =>
      intro hlm st hinv
      exact hinv
    | cons f fs ih =>
      intro hlm st hinv
      have hstep : (f :: fs).foldl (fun (st : FactState) g =>
            (addFact st g.pred g.args g.conf false).1) st =
        fs.foldl (fun (st : FactState) g =>
            (addFact st g.pred g.args g.conf false).1)
          (addFact st f.pred f.args f.conf false).1 := by rfl
      rw [hstep]
      have hnew : Derives base rules ⟨f.pred, f.args⟩ :=
        hlm f (List.mem_cons.mpr (Or.inl rfl))
      exact ih (fun g hg => hlm g (List.mem_cons.mpr (Or.inr hg))) _
        (addFact_inv st f.pred f.args f.conf false hinv hnew)
  have hempty : StateInv base rules emptyState :=
    ⟨fun f hf => absurd hf List.not_mem_nil, fun a ha => absurd ha List.not_mem_nil⟩
  exact hfold base
    (fun g hg => Derives.premise (List.mem_map.mpr ⟨g, hg, rfl⟩))
    emptyState hempty

/-- `applyHead` preserves the invariant: an uninstantiable head changes
nothing; an instantiated head is a rule instance over a body that holds,
so its instance is a consequence (`Derives.rule`). -/
theorem applyHead_inv {premises : List GFact} {program : Program}
    (rule : Rule) (hwf : rangeRestricted rule) (hr : rule ∈ program)
    (st : FactState) (h : Atom) (σ : Binding) (conf : Rat)
    (hbody : bodyHoldsList premises program rule.body σ)
    (hmem : h ∈ rule.head)
    (hinv : StateInv premises program st) :
    StateInv premises program (applyHead st h σ conf).1 := by
  simp only [applyHead]
  cases hinst : instantiateHead h σ with
  | none => exact hinv
  | some args =>
    have hD : Derives premises program ⟨h.pred, args⟩ :=
      Derives.rule hwf hr hbody h hmem rfl hinst
    exact addFact_inv st h.pred args conf true hinv hD

/-- The head fold preserves the invariant (accumulator quantified). -/
theorem applyHeads_fold_inv {premises : List GFact} {program : Program}
    (rule : Rule) (hwf : rangeRestricted rule) (hr : rule ∈ program)
    (σ : Binding) (conf : Rat)
    (hbody : bodyHoldsList premises program rule.body σ) :
    ∀ (heads : List Atom) (acc : FactState × Bool),
      (∀ h ∈ heads, h ∈ rule.head) →
      StateInv premises program acc.1 →
      StateInv premises program
        (heads.foldl
          (fun (acc : FactState × Bool) h =>
            let (stAcc, chAcc) := acc
            let (st2, ch2) := applyHead stAcc h σ conf
            (st2, chAcc ∨ ch2))
          acc).1 := by
  intro heads
  induction heads with
  | nil =>
    intro acc hheads hacc
    exact hacc
  | cons a as ih =>
    intro acc hheads hacc
    have hfold : (a :: as).foldl
        (fun (acc : FactState × Bool) h =>
          let (stAcc, chAcc) := acc
          let (st2, ch2) := applyHead stAcc h σ conf
          (st2, chAcc ∨ ch2))
        acc =
      as.foldl
        (fun (acc : FactState × Bool) h =>
          let (stAcc, chAcc) := acc
          let (st2, ch2) := applyHead stAcc h σ conf
          (st2, chAcc ∨ ch2))
        (let (stAcc, chAcc) := acc
         let (st2, ch2) := applyHead stAcc a σ conf
         (st2, chAcc ∨ ch2)) := by rfl
    rw [hfold]
    have hstepinv : StateInv premises program (applyHead acc.1 a σ conf).1 :=
      applyHead_inv rule hwf hr acc.1 a σ conf hbody
        (hheads a (List.mem_cons.mpr (Or.inl rfl))) hacc
    exact ih (let (stAcc, chAcc) := acc
              let (st2, ch2) := applyHead stAcc a σ conf
              (st2, chAcc ∨ ch2))
      (fun h hh => hheads h (List.mem_cons.mpr (Or.inr hh))) hstepinv

/-- `applyHeads` preserves the invariant. -/
theorem applyHeads_inv {premises : List GFact} {program : Program}
    (rule : Rule) (hwf : rangeRestricted rule) (hr : rule ∈ program)
    (heads : List Atom) (st : FactState) (σ : Binding) (conf : Rat)
    (hbody : bodyHoldsList premises program rule.body σ)
    (hmem : ∀ h ∈ heads, h ∈ rule.head)
    (hinv : StateInv premises program st) :
    StateInv premises program (applyHeads st heads σ conf).1 := by
  simp only [applyHeads]
  exact applyHeads_fold_inv rule hwf hr σ conf hbody heads (st, false) hmem hinv

/-- One solution's contribution preserves the invariant: its body holds
(by hypothesis at the call site), so every head instance is a
consequence. -/
theorem applySolutionStep_inv {premises : List GFact} {program : Program}
    (rule : Rule) (hwf : rangeRestricted rule) (hr : rule ∈ program)
    (st : FactState) (sol : Solution)
    (hbody : bodyHoldsList premises program rule.body sol.binding)
    (hinv : StateInv premises program st) :
    StateInv premises program (applySolutionStep st sol rule).1 := by
  simp only [applySolutionStep]
  exact applyHeads_inv rule hwf hr rule.head st sol.binding
    (clampConf (rule.conf * sol.conf)) hbody (fun h hh => hh) hinv

/-- The solution fold preserves the invariant (accumulator quantified). -/
theorem applySolutions_fold_inv {premises : List GFact} {program : Program}
    (rule : Rule) (hwf : rangeRestricted rule) (hr : rule ∈ program) :
    ∀ (sols : List Solution),
      (∀ sol ∈ sols, bodyHoldsList premises program rule.body sol.binding) →
      ∀ (acc : FactState × Bool),
      StateInv premises program acc.1 →
      StateInv premises program
        (sols.foldl
          (fun (acc : FactState × Bool) sol =>
            let (stAcc, chAcc) := acc
            let (st2, ch2) := applySolutionStep stAcc sol rule
            (st2, chAcc ∨ ch2))
          acc).1 := by
  intro sols
  induction sols with
  | nil =>
    intro hbody acc hacc
    exact hacc
  | cons sol rest ih =>
    intro hbody acc hacc
    have hfold : (sol :: rest).foldl
        (fun (acc : FactState × Bool) s =>
          let (stAcc, chAcc) := acc
          let (st2, ch2) := applySolutionStep stAcc s rule
          (st2, chAcc ∨ ch2))
        acc =
      rest.foldl
        (fun (acc : FactState × Bool) s =>
          let (stAcc, chAcc) := acc
          let (st2, ch2) := applySolutionStep stAcc s rule
          (st2, chAcc ∨ ch2))
        (let (stAcc, chAcc) := acc
         let (st2, ch2) := applySolutionStep stAcc sol rule
         (st2, chAcc ∨ ch2)) := by rfl
    rw [hfold]
    have hstepinv : StateInv premises program (applySolutionStep acc.1 sol rule).1 :=
      applySolutionStep_inv rule hwf hr acc.1 sol
        (hbody sol (List.mem_cons.mpr (Or.inl rfl))) hacc
    exact ih (fun s hs => hbody s (List.mem_cons.mpr (Or.inr hs)))
      (let (stAcc, chAcc) := acc
       let (st2, ch2) := applySolutionStep stAcc sol rule
       (st2, chAcc ∨ ch2)) hstepinv

/-- `applySolutions` preserves the invariant. -/
theorem applySolutions_inv {premises : List GFact} {program : Program}
    (rule : Rule) (hwf : rangeRestricted rule) (hr : rule ∈ program)
    (sols : List Solution)
    (hbody : ∀ sol ∈ sols, bodyHoldsList premises program rule.body sol.binding)
    (st : FactState) (hinv : StateInv premises program st) :
    StateInv premises program (applySolutions st sols rule).1 :=
  applySolutions_fold_inv rule hwf hr sols hbody (st, false) hinv

/-- One rule application preserves the invariant: the body solutions all
satisfy the body (section G), so every head instance is a consequence. -/
theorem applyRule_inv {premises : List GFact} {program : Program}
    (st : FactState) (rule : Rule)
    (hwf : rangeRestricted rule) (hr : rule ∈ program)
    (hscope : ∀ b ∈ rule.body,
      ∀ bn, swrlBuiltinName b.pred = some bn → builtinIsFilter bn)
    (hinv : StateInv premises program st) :
    StateInv premises program (applyRule st rule).1 := by
  have hsol : ∀ sol ∈ solveBody rule.body st.facts [] 1,
      bodyHoldsList premises program rule.body sol.binding := by
    intro sol hsol
    have hres := solveBody_solutions rule.body hscope st.facts [] 1 sol hinv.1 hsol
    exact hres.2
  exact applySolutions_inv rule hwf hr (solveBody rule.body st.facts [] 1) hsol st hinv

/-- One round of the rule loop preserves the invariant. -/
theorem applyRoundGo_inv {premises : List GFact} {program : Program}
    (hwf : ∀ r ∈ program, rangeRestricted r)
    (hscope : filterScoped program) :
    ∀ (maxSteps : Nat) (rs : Program) (st : FactState) (steps fired : Nat)
      (changed : Bool),
      (∀ r ∈ rs, r ∈ program) →
      StateInv premises program st →
      StateInv premises program (applyRoundGo maxSteps rs st steps fired changed).1 := by
  intro maxSteps
  intro rs
  induction rs with
  | nil =>
    intro st steps fired changed hmem hinv
    exact hinv
  | cons r rest ih =>
    intro st steps fired changed hmem hinv
    have hr : r ∈ program := hmem r (List.mem_cons.mpr (Or.inl rfl))
    have hinv2 : StateInv premises program (applyRule st r).1 :=
      applyRule_inv st r (hwf r hr) hr (hscope r hr) hinv
    have hres : applyRoundGo maxSteps (r :: rest) st steps fired changed =
        if steps ≥ maxSteps then
          (st, steps, fired, changed, true)
        else
          (let (st2, ch) := applyRule st r
           applyRoundGo maxSteps rest st2 (steps + 1)
             (if ch then fired + 1 else fired) (changed ∨ ch)) := by rfl
    rw [hres]
    split
    · exact hinv
    · show StateInv premises program
          (applyRoundGo maxSteps rest (applyRule st r).1 (steps + 1)
            (if (applyRule st r).2 then fired + 1 else fired)
            (changed ∨ (applyRule st r).2)).1
      exact ih (applyRule st r).1 (steps + 1)
        (if (applyRule st r).2 then fired + 1 else fired)
        (changed ∨ (applyRule st r).2)
        (fun s hs => hmem s (List.mem_cons.mpr (Or.inr hs))) hinv2

/-- The bounded fixpoint keeps every fact derivable: the fuel-0 exit
returns the invariant state, and each round either returns it or recurses
on it (the engine's global bound check lives inside `applyRoundGo`, so
the recursion here is plain structural on the round counter). -/
theorem runGo_inv {premises : List GFact} {program : Program}
    (hwf : ∀ r ∈ program, rangeRestricted r)
    (hscope : filterScoped program) :
    ∀ (maxSteps fuel : Nat) (st : FactState) (steps fired : Nat) (rules : Program),
      (∀ r ∈ rules, r ∈ program) →
      StateInv premises program st →
      ∀ f ∈ (runGo maxSteps fuel st steps fired rules).facts,
        Derives premises program (factKey f) := by
  intro maxSteps
  intro fuel
  induction fuel with
  | zero =>
    intro st steps fired rules hmem hinv f hf
    have hz : (runGo maxSteps 0 st steps fired rules).facts = st.facts := by
      simp [runGo]
      by_cases hr : rules = [] <;> simp [hr]
    rw [hz] at hf
    exact hinv.1 f hf
  | succ fuel' ih =>
    intro st steps fired rules hmem hinv
    have hinv2 : StateInv premises program
        (applyRound maxSteps st rules steps fired).1 :=
      applyRoundGo_inv hwf hscope maxSteps rules st steps fired false hmem hinv
    intro f hf
    cases hhit : (applyRound maxSteps st rules steps fired).2.2.2.2 with
    | true =>
      have hgo : (runGo maxSteps (fuel' + 1) st steps fired rules).facts =
          (applyRound maxSteps st rules steps fired).1.facts := by
        simp [runGo, hhit]
      rw [hgo] at hf
      exact hinv2.1 f hf
    | false =>
      cases hhc : (applyRound maxSteps st rules steps fired).2.2.2.1 with
      | true =>
        have hgo : (runGo maxSteps (fuel' + 1) st steps fired rules).facts =
            (runGo maxSteps fuel' (applyRound maxSteps st rules steps fired).1
              (applyRound maxSteps st rules steps fired).2.1
              (applyRound maxSteps st rules steps fired).2.2.1 rules).facts := by
          simp [runGo, hhit, hhc]
        rw [hgo] at hf
        exact ih (applyRound maxSteps st rules steps fired).1
          (applyRound maxSteps st rules steps fired).2.1
          (applyRound maxSteps st rules steps fired).2.2.1
          rules hmem hinv2 f hf
      | false =>
        have hgo : (runGo maxSteps (fuel' + 1) st steps fired rules).facts =
            (applyRound maxSteps st rules steps fired).1.facts := by
          simp [runGo, hhit, hhc]
        rw [hgo] at hf
        exact hinv2.1 f hf

/-! ## The soundness theorem -/

/-- **R757.3 — rule soundness.** Every fact the rule reasoner derives
from a range-restricted, filter-scoped program over the asserted premises
is a logical consequence of those premises: the reasoner never derives a
fact the premises do not entail. -/
theorem rules_are_sound (base : List GFact) (rules : Program) (maxSteps : Nat)
    (hwf : ∀ r ∈ rules, rangeRestricted r)
    (hscope : filterScoped rules) :
    ∀ f ∈ (runBounded base rules maxSteps).facts,
      Derives base rules (factKey f) :=
  runGo_inv hwf hscope maxSteps maxSteps (seedState base) 0 0 rules
    (fun _ hr => hr) (seedState_inv base rules)

/-! ## Minimality: the counter-model IS the least fixpoint

`Derives` is contained in every model (induction on the consequence
relation, via the mutual recursor whose rule case carries the body
inductive hypotheses),
so a non-derivable atom is falsified by `Derives` itself: derivable iff
true in every model. -/

/-- Every model of the premises and program contains every consequence. -/
theorem derives_minimal {premises : List GFact} {program : Program}
    (M : GAtom → Prop) (hM : isModel premises program M)
    (a : GAtom) (t : Derives premises program a) : M a := by
  refine Derives.rec
    (motive_1 := fun a _ => M a)
    (motive_2 := fun b σ _ => atomHolds M σ b)
    ?premise ?rule ?rename ?fact ?builtin t
  · intro a' h
    have hmap : ∃ f ∈ premises, factKey f = a' := List.mem_map.mp h
    cases hmap with
    | intro f hf =>
      cases hf with
      | intro hfm hfeq =>
        have hMf : M (factKey f) := hM.1 f hfm
        rw [hfeq] at hMf
        exact hMf
  · intro a' r σ hwf hr hbody h hmem hpred hinst ih
    have hbAH : ∀ b ∈ r.body, atomHolds M σ b := fun b hb => ih b hb
    have hhead : headHolds M σ h := hM.2.1 r hr σ hbAH h hmem
    simp only [headHolds, hinst] at hhead
    rw [hpred] at hhead
    exact hhead
  · intro a' q h hm ihM
    exact hM.2.2 hm ihM
  · intro b σ hnb args hinst h ihM
    simp only [atomHolds, hnb]
    exact ⟨args, hinst, ihM⟩
  · intro b σ n hbn h
    simp only [atomHolds, hbn]
    exact h

/-- **Derivable ↔ true in every model** — the two readings of "logical
consequence" coincide: `Derives` is the least fixpoint, and the least
fixpoint is itself a model. -/
theorem derives_iff_all_models (premises : List GFact) (program : Program)
    (hwfP : ∀ r ∈ program, rangeRestricted r) (a : GAtom) :
    Derives premises program a ↔
      ∀ M, isModel premises program M → M a := by
  constructor
  · intro hD M hM
    exact derives_minimal M hM a hD
  · intro h
    exact h (Derives premises program) (derives_is_model premises program hwfP)

end ReasonerModel
