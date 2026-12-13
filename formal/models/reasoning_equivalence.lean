import models.reasoning_fixpoint

/-!
# Interactive-path equivalence (MEDULLA-FEDERATED-QUERY-R757.7)

The row: the interactive tableau reasoning path over the shipped core
schema answers exactly what the reference (first-order, RDFS/RL Horn
fragment) semantics answers — over the datalog engine's
interactive/reason-facts surface the bound test is
`tests/formal/test_reasoning_equivalence.py::test_answers_match_the_reference_semantics`.

This file proves the equivalence for the engine's bounded-run result
state, under two structural scopings that mirror the engine's own
language boundary:

* **pure Horn** (`pureHorn`): no built-in atoms in any body. The
  semantic side then speaks only of fact atoms; producer built-ins
  (which grow the value space) stay on the differential-oracle side
  (engine↔model mirror, committed fixtures), where they are checked
  value-by-value rather than by a model-theoretic argument.
* **IRI predicates** (`predsAreIRIs`): every predicate of every rule
  (head and body) is an explicit IRI (`<...>`). This collapses
  `predMatches` to exact matching for rule predicates: an IRI rule
  predicate never matches a different fact predicate through the
  local-name branch (that branch is guarded by
  `!rulePred.startsWith "<"`).

The IRI scoping is mathematically necessary, not a convenience: the
consequence relation `Derives` contains a `rename` constructor that
derives BARE-predicate atoms (`knows(...)`) from their IRI counterparts
(`<http://…#knows>(...)`), mirroring the engine's local-name predicate
identification. The engine's fact list never states those bare atoms —
it stores only premise keys and rule-head instances — so engine answers
are a strict subset of `Derives` for bare-predicate atoms in general.
The equivalence is therefore stated for IRI-predicate atoms, which is
exactly the fragment where the engine's predicate identification is
the identity. (The planted divergent program for the bound test is a
bare-pred identification program violating `predsAreIRIs`.)

Direction 1 (engine ⊆ semantics) is `rules_are_sound` (R757.3): every
stored fact is a consequence. Direction 2 (semantics ⊆ engine) is the
content of this file: for a COMPLETED bounded run, every consequence
with an IRI predicate is stored. The proof routes the consequence
through the evaluator's own enumeration (`solveBody_witness`: the body
join finds the witness combination of the consequence's ground
binding) and then uses the fixpoint contract (R757.5): a completed run
leaves every rule application unchanged, so the head instance the
enumeration found was ALREADY stored.
-/

namespace ReasonerModel

/-! ## The two structural scopings -/

/-- **Pure Horn**: no body atom of any rule is a built-in. The semantic
side of the equivalence speaks only of fact atoms; built-ins are
declared background theory (module docs) and stay on the
differential-oracle side. -/
def pureHorn (program : Program) : Prop :=
  ∀ r ∈ program, ∀ b ∈ r.body, swrlBuiltinName b.pred = none

/-- **IRI-scoped**: every predicate of every rule — head or body — is an
explicit IRI (`<...>`). Under this scoping `predMatches p q` with `p` a
rule predicate forces `p == q` (the local-name branch is guarded by
`!p.startsWith "<"`), so predicate identification is the identity and
the engine's fact list can state every derived atom. -/
def predsAreIRIs (program : Program) : Prop :=
  ∀ r ∈ program, ∀ a ∈ r.head ++ r.body, a.pred.startsWith "<" = true

/-- Pure Horn implies the semantic file's built-in scoping: with no
built-ins at all, the filter condition is vacuous. -/
theorem pureHorn_filterScoped {program : Program} (hpure : pureHorn program) :
    filterScoped program := by
  intro r hr b hb bn hbn
  have hnone : swrlBuiltinName b.pred = none := hpure r hr b hb
  have hc : (none : Option String) = some bn := hnone.symm.trans hbn
  simp at hc

/-! ## String-beq bridges (BEq String is `decide`-based) -/

/-- String equality is decidable via `BEq`: `(x == y)` IS
`decide (x = y)`. -/
theorem string_beq_eq (x y : String) : (x == y) = decide (x = y) := rfl

/-- `beq = true` gives equality. -/
theorem string_eq_of_beq {x y : String} (h : (x == y) = true) : x = y :=
  of_decide_eq_true (by rw [← string_beq_eq]; exact h)

/-- Equality gives `beq = true`. -/
theorem string_beq_of_eq {x y : String} (h : x = y) : (x == y) = true := by
  rw [string_beq_eq, decide_eq_true_eq]
  exact h

/-- `beq = true` on argument lists gives list equality (structural
`BEq` on lists, element-wise). -/
theorem listStr_beq_eq :
    ∀ {xs ys : List String}, (xs == ys) = true → xs = ys := by
  intro xs
  induction xs with
  | nil =>
    intro ys h
    cases ys with
    | nil => rfl
    | cons y ys' =>
      have hfalse : (([] : List String) == (y :: ys')) = false := by rfl
      rw [hfalse] at h
      simp at h
  | cons x xs' ih =>
    intro ys h
    cases ys with
    | nil =>
      have hfalse : ((x :: xs') == ([] : List String)) = false := by rfl
      rw [hfalse] at h
      simp at h
    | cons y ys' =>
      have hcons : ((x :: xs') == (y :: ys')) = ((x == y) && (xs' == ys')) := by rfl
      rw [hcons] at h
      have hxy : (x == y) = true := by
        cases hA : x == y with
        | true => rfl
        | false =>
          have hz : ((x == y) && (xs' == ys')) = false := by simp [hA]
          rw [h] at hz
          simp at hz
      have hrest : (xs' == ys') = true := by
        cases hB : xs' == ys' with
        | true => rfl
        | false =>
          have hz : ((x == y) && (xs' == ys')) = false := by simp [hB]
          rw [h] at hz
          simp at hz
      have hxy' : x = y := string_eq_of_beq hxy
      have hrest' : xs' = ys' := ih (ys := ys') hrest
      rw [hxy', hrest']

/-! ## `find?` specification -/

/-- A fact found by `find?` is in the list and matches the predicate. -/
theorem find_some_spec {α : Type} (p : α → Bool) :
    ∀ (l : List α) (f : α), l.find? p = some f → f ∈ l ∧ p f = true := by
  intro l
  induction l with
  | nil =>
    intro f hf
    have hnil : ([] : List α).find? p = none := rfl
    rw [hnil] at hf
    simp at hf
  | cons y ys ih =>
    intro f hf
    rw [List.find?_cons] at hf
    cases hp : p y with
    | true =>
      have hfy : y = f := by simpa [hp] using hf
      subst hfy
      exact ⟨List.mem_cons.mpr (Or.inl rfl), hp⟩
    | false =>
      have hrec : ys.find? p = some f := by simpa [hp] using hf
      have := ih f hrec
      exact ⟨List.mem_cons.mpr (Or.inr this.1), this.2⟩

/-- `findFact`'s specification: a hit is in the state's fact list and
shares the key. -/
theorem findFact_spec {st : FactState} {pred : String} {args : List String}
    {f : GFact} (h : findFact st pred args = some f) :
    f ∈ st.facts ∧ f.pred = pred ∧ f.args = args := by
  dsimp only [findFact] at h
  have := find_some_spec (fun g => g.pred == pred && g.args == args) st.facts f h
  have hpred : (f.pred == pred) = true := by
    cases hA : f.pred == pred with
    | true => rfl
    | false =>
      have hcond : (f.pred == pred && f.args == args) = false := by
        simp [hA]
      rw [this.2] at hcond
      simp at hcond
  have hargs : (f.args == args) = true := by
    cases hB : f.args == args with
    | true => rfl
    | false =>
      have hcond : (f.pred == pred && f.args == args) = false := by
        simp [hB]
      rw [this.2] at hcond
      simp at hcond
  exact ⟨this.1, string_eq_of_beq hpred, listStr_beq_eq hargs⟩

/-! ## Bindings: `bindOne` does not touch other keys -/

/-- Filtering out one key does not change the first hit for any OTHER
key. -/
theorem find_filter_neq {l : List (String × String)} {k v : String}
    (hv : v ≠ k) :
    (l.filter (fun e => e.1 ≠ v)).find? (fun e => e.1 == k) =
      l.find? (fun e => e.1 == k) := by
  induction l with
  | nil => rfl
  | cons y ys ih =>
    cases Classical.em (y.1 ≠ v) with
    | inl hyv =>
      have hcons : ((y :: ys).filter (fun e => e.1 ≠ v)) =
          y :: ys.filter (fun e => e.1 ≠ v) := by
        simp [hyv]
      rw [hcons]
      cases hyb : y.1 == k with
      | true => simp [hyb]
      | false =>
        have hlhs : ((y :: ys.filter (fun e => e.1 ≠ v)).find?
            (fun e => e.1 == k)) =
            (ys.filter (fun e => e.1 ≠ v)).find? (fun e => e.1 == k) := by
          simp [hyb]
        have hrhs : ((y :: ys).find? (fun e => e.1 == k)) =
            ys.find? (fun e => e.1 == k) := by
          simp [hyb]
        rw [hlhs, hrhs]
        exact ih
    | inr hyv =>
      have hyv' : ¬(y.1 ≠ v) := hyv
      have hy1v : y.1 = v :=
        Classical.byContradiction (fun hne => hyv' hne)
      have hcons : ((y :: ys).filter (fun e => e.1 ≠ v)) =
          ys.filter (fun e => e.1 ≠ v) := by
        simp [hyv']
      rw [hcons]
      cases hyb : y.1 == k with
      | true =>
        have hy1k : y.1 = k := string_eq_of_beq hyb
        have hvc : v = k := hy1v.symm.trans hy1k
        exact absurd hvc hv
      | false =>
        have hrhs : ((y :: ys).find? (fun e => e.1 == k)) =
            ys.find? (fun e => e.1 == k) := by
          simp [hyb]
        rw [hrhs]
        exact ih

/-- `bindOne` changes the lookup only for the bound key. -/
theorem lookupB_bindOne_ne (bs : Binding) (v v' val : String) (hv : v' ≠ v) :
    lookupB (bindOne bs v val) v' = lookupB bs v' := by
  have h1 : bindOne bs v val = (v, val) :: bs.filter (fun p => p.1 ≠ v) := rfl
  rw [h1]
  dsimp only [lookupB]
  have hcons : (((v, val) :: bs.filter (fun p => p.1 ≠ v)).find?
      (fun p => p.1 == v')) =
      ((bs.filter (fun p => p.1 ≠ v)).find? (fun p => p.1 == v')) := by
    cases hyb : v == v' with
    | true =>
      have hvc : v = v' := string_eq_of_beq hyb
      exact absurd hvc.symm hv
    | false =>
      simp [hyb]
  rw [hcons]
  exact congrArg (fun o => o.map Prod.snd)
    (find_filter_neq (k := v') (v := v) (fun h => hv h.symm))

/-! ## Instantiation: length and reverse agreement transfer -/

/-- `instantiateArgs` produces one value per term. -/
theorem instantiateArgs_length (ts : List Term) :
    ∀ (σ : Binding) (xs : List String),
      instantiateArgs ts σ = some xs → xs.length = ts.length := by
  induction ts with
  | nil =>
    intro σ xs h
    have h0 : instantiateArgs ([] : List Term) σ = some ([] : List String) := rfl
    have hsome : some ([] : List String) = some xs := by rw [← h0]; exact h
    have hnil : xs = [] := by simpa using hsome
    rw [hnil]
    rfl
  | cons t rest ih =>
    intro σ xs h
    cases t with
    | konst c =>
      simp only [instantiateArgs] at h
      cases hrs : instantiateArgs rest σ with
      | none =>
        simp only [hrs] at h
        cases h
      | some rs =>
        have hlen := ih σ rs hrs
        have hxs : xs = c :: rs := by simpa [hrs] using h.symm
        rw [hxs]
        simp [hlen]
    | var v =>
      simp only [instantiateArgs] at h
      revert h
      generalize hlv : lookupB σ v = lvo
      cases lvo with
      | none =>
        intro h
        dsimp at h
        cases h
      | some val =>
        intro h
        dsimp at h
        cases hrs : instantiateArgs rest σ with
        | none =>
          simp only [hrs] at h
          cases h
        | some rs =>
          have hlen := ih σ rs hrs
          have hxs : xs = val :: rs := by simpa [hrs] using h.symm
          rw [hxs]
          simp [hlen]

/-- **Reverse agreement transfer.** If `bs` carries every value `σ`
assigns to the terms' variables, instantiation succeeds under `bs` with
the same result. (Mirror of `instantiateArgs_agree`, with the agreement
pointed the other way — the direction the completeness proof needs.) -/
theorem instantiateArgs_agree_rev (ts : List Term) (bs σ : Binding)
    (hagree : ∀ t ∈ ts, ∀ v w, t = Term.var v →
      lookupB σ v = some w → lookupB bs v = some w) :
    ∀ xs, instantiateArgs ts σ = some xs → instantiateArgs ts bs = some xs := by
  induction ts with
  | nil =>
    intro xs h
    have h0 : instantiateArgs ([] : List Term) σ = some ([] : List String) := rfl
    have hsome : some ([] : List String) = some xs := by rw [← h0]; exact h
    have hnil : xs = [] := by simpa using hsome
    subst hnil
    rfl
  | cons t rest ih =>
    intro xs h
    cases t with
    | konst c =>
      simp only [instantiateArgs] at h
      cases hrs : instantiateArgs rest σ with
      | none =>
        simp only [hrs] at h
        cases h
      | some rs =>
        have hrsbs : instantiateArgs rest bs = some rs :=
          ih (fun t' ht' v w htv =>
            hagree t' (List.mem_cons.mpr (Or.inr ht')) v w htv) rs hrs
        have hxs : xs = c :: rs := by simpa [hrs] using h.symm
        simp only [instantiateArgs, hrsbs, hxs]
        rfl
    | var v =>
      simp only [instantiateArgs] at h
      revert h
      generalize hlv : lookupB σ v = lvo
      cases lvo with
      | none =>
        intro h
        dsimp at h
        cases h
      | some val =>
        intro h
        dsimp at h
        have hlvbs : lookupB bs v = some val :=
          hagree (Term.var v) (List.mem_cons.mpr (Or.inl rfl)) v val rfl hlv
        cases hrs : instantiateArgs rest σ with
        | none =>
          simp only [hrs] at h
          cases h
        | some rs =>
          have hrsbs : instantiateArgs rest bs = some rs :=
            ih (fun t' ht' v' w htv =>
              hagree t' (List.mem_cons.mpr (Or.inr ht')) v' w htv) rs hrs
          have hxs : xs = val :: rs := by simpa [hrs] using h.symm
          simp only [instantiateArgs, hlvbs, hrsbs, hxs]
          rfl

/-! ## `bodyVars` membership bridge -/

/-- A variable occurs in the atom list iff it occurs as a `Term.var`
argument of one of the atoms. -/
theorem bodyVars_mem {atoms : List Atom} {v : String} :
    v ∈ bodyVars atoms ↔
      ∃ b ∈ atoms, ∃ t ∈ b.args, t = Term.var v := by
  simp only [bodyVars, List.mem_flatMap]
  constructor
  · intro h
    cases h with
    | intro b hb =>
      cases hb with
      | intro hbin hmem =>
        cases hmem with
        | intro t ht =>
          cases ht with
          | intro hpt hvt =>
            cases t with
            | konst c =>
              have hnil : v ∈ ([] : List String) := hvt
              have hfalse : False := List.not_mem_nil hnil
              cases hfalse
            | var w =>
              have hvw : v = w := List.mem_singleton.mp hvt
              exact ⟨b, hbin, Term.var w, hpt, by rw [hvw]⟩
  · intro h
    cases h with
    | intro b hb =>
      cases hb with
      | intro hbin hvt =>
        cases hvt with
        | intro t ht =>
          cases ht with
          | intro hpt hteq =>
            refine ⟨b, hbin, t, hpt, ?_⟩
            rw [hteq]
            exact List.mem_singleton.mpr rfl

/-! ## Preservation of stored atoms through the evaluator -/

/-- An atom is STORED in a state when the state's fact list states it. -/
def stateHolds (st : FactState) (a : GAtom) : Prop :=
  ∃ f ∈ st.facts, factKey f = a

/-- `addFact` on a fact's own key puts that key into the resulting state:
either the key is new (the fact is appended) or an old fact with that key
is already in the list (or its confidence is rewritten in place — the key
survives either way). -/
theorem addFact_self_key {st : FactState} {f : GFact} :
    stateHolds (addFact st f.pred f.args f.conf false).1 (factKey f) := by
  cases hf : findFact st f.pred f.args with
  | none =>
    have hnew : addFact st f.pred f.args f.conf false =
        (addFactNew st f.pred f.args f.conf false, true) := by
      simp [addFact, hf]
    have h1 : (addFact st f.pred f.args f.conf false).1 =
        addFactNew st f.pred f.args f.conf false := by rw [hnew]
    have hproj : (addFactNew st f.pred f.args f.conf false).facts =
        st.facts ++ [⟨f.pred, f.args, clampConf f.conf⟩] := rfl
    refine ⟨⟨f.pred, f.args, clampConf f.conf⟩, ?_, rfl⟩
    rw [h1, hproj]
    exact List.mem_append.mpr (Or.inr (List.mem_singleton.mpr rfl))
  | some old =>
    have := findFact_spec hf
    have hok : factKey old = factKey f := by
      have h1 : old.pred = f.pred := this.2.1
      have h2 : old.args = f.args := this.2.2
      have heta1 : factKey old = (⟨old.pred, old.args⟩ : GAtom) := rfl
      have heta2 : factKey f = (⟨f.pred, f.args⟩ : GAtom) := rfl
      rw [heta1, heta2, h1, h2]
    simp only [addFact, hf, addFactRaised]
    split
    · -- raised: the fact list is a conf-only rewrite; the key survives
      refine ⟨(if old.pred == f.pred && old.args == f.args then
          { old with conf := rmax old.conf (clampConf f.conf) } else old),
          List.mem_map.mpr ⟨old, this.1, rfl⟩, ?_⟩
      cases hbeq : (old.pred == f.pred && old.args == f.args) with
      | true =>
        simp
        have hk : factKey ({ old with conf := rmax old.conf (clampConf f.conf) } : GFact)
            = factKey old := rfl
        rw [hk]
        exact hok
      | false =>
        simp
        exact hok
    · -- not raised: the state is returned verbatim
      exact ⟨old, this.1, hok⟩

/-- `addFact` preserves the stored-ness of every other atom: a new
membership only appends, and a confidence rewrite changes confidences but
never keys. -/
theorem addFact_preserves_stateHolds {st : FactState} {pred : String}
    {args : List String} {conf : Rat} {origin : Bool} {g : GFact}
    (h : stateHolds st (factKey g)) :
    stateHolds (addFact st pred args conf origin).1 (factKey g) := by
  dsimp only [stateHolds] at h ⊢
  cases h with
  | intro f hf =>
    cases hf with
    | intro hfm hfg =>
      cases hfind : findFact st pred args with
      | none =>
        have hnew : addFact st pred args conf origin =
            (addFactNew st pred args conf origin, true) := by
          simp [addFact, hfind]
        have h1 : (addFact st pred args conf origin).1 =
            addFactNew st pred args conf origin := by rw [hnew]
        have hproj : (addFactNew st pred args conf origin).facts =
            st.facts ++ [⟨pred, args, clampConf conf⟩] := rfl
        refine ⟨f, ?_, hfg⟩
        rw [h1, hproj]
        exact List.mem_append.mpr (Or.inl hfm)
      | some old =>
        simp only [addFact, hfind, addFactRaised]
        split
        · refine ⟨(if f.pred == pred && f.args == args then
              { f with conf := rmax old.conf (clampConf conf) } else f),
              List.mem_map.mpr ⟨f, hfm, rfl⟩, ?_⟩
          cases hbeq : (f.pred == pred && f.args == args) with
          | true =>
            simp
            have hk : factKey ({ f with conf := rmax old.conf (clampConf conf) } : GFact)
                = factKey f := rfl
            rw [hk]
            exact hfg
          | false =>
            simp
            exact hfg
        · have hz : ((st, false) : FactState × Bool).1 = st := rfl
          rw [hz]
          exact ⟨f, hfm, hfg⟩

/-- One head atom application preserves the stored-ness of every atom. -/
theorem applyHead_stateHolds {st : FactState} {h : Atom} {σ : Binding}
    {conf : Rat} {g : GFact}
    (hg : stateHolds st (factKey g)) :
    stateHolds (applyHead st h σ conf).1 (factKey g) := by
  cases hinst : instantiateHead h σ with
  | none =>
    have hz : applyHead st h σ conf = (st, false) := by
      simp [applyHead, hinst]
    have h1 : (applyHead st h σ conf).1 = st := by rw [hz]
    rw [h1]
    exact hg
  | some args =>
    have hz : applyHead st h σ conf = addFact st h.pred args conf true := by
      simp [applyHead, hinst]
    have h1 : (applyHead st h σ conf).1 =
        (addFact st h.pred args conf true).1 := by rw [hz]
    rw [h1]
    exact addFact_preserves_stateHolds hg

/-- The head fold preserves the stored-ness of every atom (induction on
the head list, generalising the incoming state and changed flag). -/
theorem applyHeads_stateHolds :
    ∀ (heads : List Atom) (st : FactState) (σ : Binding) (conf : Rat)
      (ch0 : Bool) (g : GFact),
      stateHolds st (factKey g) →
      stateHolds (heads.foldl
          (fun (acc : FactState × Bool) h =>
            let (stAcc, chAcc) := acc
            let (s2, c2) := applyHead stAcc h σ conf
            (s2, chAcc ∨ c2))
          (st, ch0)).1 (factKey g) := by
  intro heads
  induction heads with
  | nil =>
    intro st σ conf ch0 g hg
    have hz : ([] : List Atom).foldl
        (fun (acc : FactState × Bool) h =>
          let (stAcc, chAcc) := acc
          let (s2, c2) := applyHead stAcc h σ conf
          (s2, chAcc ∨ c2))
        (st, ch0) = (st, ch0) := by rfl
    rw [hz]
    exact hg
  | cons h rest ih =>
    intro st σ conf ch0 g hg
    have hcons : (h :: rest).foldl
        (fun (acc : FactState × Bool) hh =>
          let (stAcc, chAcc) := acc
          let (s2, c2) := applyHead stAcc hh σ conf
          (s2, chAcc ∨ c2))
        (st, ch0) =
        rest.foldl
          (fun (acc : FactState × Bool) hh =>
            let (stAcc, chAcc) := acc
            let (s2, c2) := applyHead stAcc hh σ conf
            (s2, chAcc ∨ c2))
          ((applyHead st h σ conf).1,
           (ch0 ∨ (applyHead st h σ conf).2 : Bool)) := by rfl
    rw [hcons]
    exact ih (applyHead st h σ conf).1 σ conf
      (ch0 ∨ (applyHead st h σ conf).2 : Bool) g
      (applyHead_stateHolds hg)

/-- One solution step preserves the stored-ness of every atom. -/
theorem applySolutionStep_stateHolds {st : FactState} {sol : Solution}
    {rule : Rule} {g : GFact}
    (hg : stateHolds st (factKey g)) :
    stateHolds (applySolutionStep st sol rule).1 (factKey g) :=
  applyHeads_stateHolds rule.head st sol.binding
    (clampConf (rule.conf * sol.conf)) false g hg

/-- The solution fold preserves the stored-ness of every atom. -/
theorem applySolutions_stateHolds :
    ∀ (sols : List Solution) (st : FactState) (rule : Rule) (ch0 : Bool) (g : GFact),
      stateHolds st (factKey g) →
      stateHolds (sols.foldl
          (fun (acc : FactState × Bool) sol =>
            let (stAcc, chAcc) := acc
            let (s2, c2) := applySolutionStep stAcc sol rule
            (s2, chAcc ∨ c2))
          (st, ch0)).1 (factKey g) := by
  intro sols
  induction sols with
  | nil =>
    intro st rule ch0 g hg
    have hz : ([] : List Solution).foldl
        (fun (acc : FactState × Bool) sol =>
          let (stAcc, chAcc) := acc
          let (s2, c2) := applySolutionStep stAcc sol rule
          (s2, chAcc ∨ c2))
        (st, ch0) = (st, ch0) := by rfl
    rw [hz]
    exact hg
  | cons sol rest ih =>
    intro st rule ch0 g hg
    have hcons : (sol :: rest).foldl
        (fun (acc : FactState × Bool) s =>
          let (stAcc, chAcc) := acc
          let (s2, c2) := applySolutionStep stAcc s rule
          (s2, chAcc ∨ c2))
        (st, ch0) =
        rest.foldl
          (fun (acc : FactState × Bool) s =>
            let (stAcc, chAcc) := acc
            let (s2, c2) := applySolutionStep stAcc s rule
            (s2, chAcc ∨ c2))
          ((applySolutionStep st sol rule).1,
           (ch0 ∨ (applySolutionStep st sol rule).2 : Bool)) := by rfl
    rw [hcons]
    exact ih (applySolutionStep st sol rule).1 rule
      (ch0 ∨ (applySolutionStep st sol rule).2 : Bool) g
      (applySolutionStep_stateHolds hg)

/-- One rule application preserves the stored-ness of every atom. -/
theorem applyRule_stateHolds (st : FactState) (rule : Rule) (g : GFact)
    (hg : stateHolds st (factKey g)) :
    stateHolds (applyRule st rule).1 (factKey g) :=
  applySolutions_stateHolds (solveBody rule.body st.facts [] 1) st rule false g hg

/-- One round fold preserves the stored-ness of every atom (induction on
the rule list; the engine's bound check happens BEFORE every touch, and
a touch only rewrites confidences or appends — keys never disappear). -/
theorem applyRoundGo_stateHolds (maxSteps : Nat) :
    ∀ (rs : Program) (st : FactState) (steps fired : Nat) (changed0 : Bool)
      (g : GFact),
      stateHolds st (factKey g) →
      stateHolds (applyRoundGo maxSteps rs st steps fired changed0).1 (factKey g) := by
  intro rs
  induction rs with
  | nil =>
    intro st steps fired changed0 g hg
    have hz : applyRoundGo maxSteps [] st steps fired changed0 =
        (st, steps, fired, changed0, false) := by rfl
    rw [hz]
    exact hg
  | cons r rest ih =>
    intro st steps fired changed0 g hg
    have hres : applyRoundGo maxSteps (r :: rest) st steps fired changed0 =
        if steps ≥ maxSteps then
          (st, steps, fired, changed0, true)
        else
          (let (stx, ch) := applyRule st r
           applyRoundGo maxSteps rest stx (steps + 1)
             (if ch then fired + 1 else fired) (changed0 ∨ ch)) := by rfl
    rw [hres]
    split
    · exact hg
    · exact ih (applyRule st r).1 (steps + 1)
        (if (applyRule st r).2 then fired + 1 else fired)
        (changed0 ∨ (applyRule st r).2) g
        (applyRule_stateHolds st r g hg)

/-- **Premise survival, run level.** Every atom stored before a bounded
run is stored after it: the fact list only grows (by key) through the
whole fixpoint computation. -/
theorem runGo_facts_superset (maxSteps : Nat) :
    ∀ (fuel : Nat) (st : FactState) (steps fired : Nat) (rules : Program)
      (g : GFact),
      stateHolds st (factKey g) →
      ∃ f ∈ (runGo maxSteps fuel st steps fired rules).facts,
        factKey f = factKey g := by
  intro fuel
  induction fuel with
  | zero =>
    intro st steps fired rules g hg
    have hz : (runGo maxSteps 0 st steps fired rules).facts = st.facts := by
      cases rules with
      | nil => simp [runGo]
      | cons r rest => simp [runGo]
    rw [hz]
    exact hg
  | succ fuel' ih =>
    intro st steps fired rules g hg
    cases hround : applyRound maxSteps st rules steps fired with
    | mk st2 p =>
      cases p with
      | mk steps2 q =>
        cases q with
        | mk fired2 r3 =>
          cases r3 with
          | mk changed hit =>
            have hpg : stateHolds (applyRound maxSteps st rules steps fired).1
                (factKey g) :=
              applyRoundGo_stateHolds maxSteps rules st steps fired false g hg
            cases hit with
            | true =>
              have hgo : (runGo maxSteps (fuel' + 1) st steps fired rules).facts
                  = st2.facts := by
                simp [runGo, hround]
              rw [hgo]
              rw [hround] at hpg
              exact hpg
            | false =>
              cases changed with
              | true =>
                have hgo : (runGo maxSteps (fuel' + 1) st steps fired rules) =
                    runGo maxSteps fuel' st2 steps2 fired2 rules := by
                  simp [runGo, hround]
                rw [hgo]
                rw [hround] at hpg
                exact ih st2 steps2 fired2 rules g hpg
              | false =>
                have hgo : (runGo maxSteps (fuel' + 1) st steps fired rules).facts
                    = st2.facts := by
                  simp [runGo, hround]
                rw [hgo]
                rw [hround] at hpg
                exact hpg

/-- The seed fold preserves stored-ness (induction on the fact list,
generalising the incoming state). -/
theorem foldl_preserves_stateHolds :
    ∀ (l : List GFact) (S : FactState) (f : GFact),
      stateHolds S (factKey f) →
      stateHolds (l.foldl
          (fun (acc : FactState) (g : GFact) =>
            (addFact acc g.pred g.args g.conf false).1)
          S) (factKey f) := by
  intro l
  induction l with
  | nil =>
    intro S f hg
    have hz : ([] : List GFact).foldl
        (fun (acc : FactState) (g : GFact) =>
          (addFact acc g.pred g.args g.conf false).1)
        S = S := by rfl
    rw [hz]
    exact hg
  | cons g rest ih =>
    intro S f hg
    have hcons : (g :: rest).foldl
        (fun (acc : FactState) (g' : GFact) =>
          (addFact acc g'.pred g'.args g'.conf false).1)
        S =
        rest.foldl
          (fun (acc : FactState) (g' : GFact) =>
            (addFact acc g'.pred g'.args g'.conf false).1)
          ((addFact S g.pred g.args g.conf false).1) := by rfl
    rw [hcons]
    exact ih ((addFact S g.pred g.args g.conf false).1) f
      (addFact_preserves_stateHolds hg)

/-- Every premise atom is stored by the seed state: folding the input
fact list puts every input fact's key into the state. -/
theorem foldl_stateHolds_of_mem :
    ∀ (rest : List GFact) (S : FactState) (f : GFact), f ∈ rest →
      stateHolds (rest.foldl
          (fun (acc : FactState) (g : GFact) =>
            (addFact acc g.pred g.args g.conf false).1)
          S) (factKey f) := by
  intro rest
  induction rest with
  | nil =>
    intro S f hf
    cases hf
  | cons g rest ih =>
    intro S f hf
    cases hf with
    | head =>
      have hstep : stateHolds
          ((addFact S g.pred g.args g.conf false).1) (factKey g) :=
        addFact_self_key
      have hcons : (g :: rest).foldl
          (fun (acc : FactState) (g' : GFact) =>
            (addFact acc g'.pred g'.args g'.conf false).1)
          S =
          rest.foldl
            (fun (acc : FactState) (g' : GFact) =>
              (addFact acc g'.pred g'.args g'.conf false).1)
            ((addFact S g.pred g.args g.conf false).1) := by rfl
      rw [hcons]
      exact foldl_preserves_stateHolds rest
        ((addFact S g.pred g.args g.conf false).1) g hstep
    | tail b' hmem =>
      have hcons : (g :: rest).foldl
          (fun (acc : FactState) (g' : GFact) =>
            (addFact acc g'.pred g'.args g'.conf false).1)
          S =
          rest.foldl
            (fun (acc : FactState) (g' : GFact) =>
              (addFact acc g'.pred g'.args g'.conf false).1)
            ((addFact S g.pred g.args g.conf false).1) := by rfl
      rw [hcons]
      exact ih ((addFact S g.pred g.args g.conf false).1) f hmem

/-- **Premise storage.** Every atom asserted in the premise list is
stored by the seed state. -/
theorem seedState_stateHolds_of_mem {base : List GFact} {f : GFact}
    (hf : f ∈ base) : stateHolds (seedState base) (factKey f) := by
  dsimp only [seedState]
  exact foldl_stateHolds_of_mem base emptyState f hf

/-- An IRI predicate matched against itself: `predMatches` is true (the
exact-match branch). -/
theorem predMatches_self (p : String) : predMatches p p = true := by
  dsimp only [predMatches]
  have h1 : (p == p) = true := by
    rw [string_beq_eq, decide_eq_true_eq]
  rw [h1]
  exact rfl

/-! ## Chunk 2c: the body join finds every stored consequence -/

/-- Binding a key makes that key resolve to the bound value. -/
theorem lookupB_bindOne_self (bs : Binding) (v val : String) :
    lookupB (bindOne bs v val) v = some val := by
  have h1 : bindOne bs v val = (v, val) :: bs.filter (fun p => p.1 != v) := rfl
  rw [h1]
  dsimp only [lookupB]
  have hfind : (((v, val) : String × String) ::
      bs.filter (fun p => p.1 != v)).find? (fun p => p.1 == v) =
      some (v, val) := by
    rw [List.find?_cons]
    simp
  rw [hfind]
  rfl

/-- `bindArgs` binds only the variables occurring in the argument terms:
keys outside the term variables are untouched. -/
theorem bindArgs_outside (as : List Term) :
    ∀ (ts : List String) (bs bs' : Binding),
      bindArgs as ts bs = some bs' →
      ∀ v, (∀ t ∈ as, t ≠ Term.var v) → lookupB bs' v = lookupB bs v := by
  induction as with
  | nil =>
    intro ts bs bs' h v _hout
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
    intro ts bs bs' h v hout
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
      | some bs₁ =>
        simp only [hba] at h
        have hrest : lookupB bs' v = lookupB bs₁ v :=
          ih ts' bs₁ bs' h v
            (fun t' ht' => hout t' (List.mem_cons.mpr (Or.inr ht')))
        have hkeep : lookupB bs₁ v = lookupB bs v := by
          cases a with
          | konst c =>
            have hck := bindArg_konst hba
            rw [hck.2]
          | var w =>
            have hne : w ≠ v := by
              intro hwv
              have hbad := hout (Term.var w) (List.mem_cons.mpr (Or.inl rfl))
              rw [hwv] at hbad
              exact hbad rfl
            cases hlw : lookupB bs w with
            | some b =>
              have hvc := bindArg_var_eq hba b hlw
              rw [hvc.2]
            | none =>
              have hnc := bindArg_var_none hba hlw
              rw [hnc.1]
              exact lookupB_bindOne_ne bs w v t (Ne.symm hne)
        exact hrest.trans hkeep

/-- Two bindings instantiating the same terms to the same values agree on
every variable occurring in the terms. -/
theorem instantiateArgs_var_values (ts : List Term) :
    ∀ (bs σ : Binding) (xs : List String),
      instantiateArgs ts bs = some xs →
      instantiateArgs ts σ = some xs →
      ∀ v, (∃ t ∈ ts, t = Term.var v) → lookupB bs v = lookupB σ v := by
  induction ts with
  | nil =>
    intro bs σ xs _hbs _hσ v hv
    cases hv with
    | intro t ht =>
      cases ht with
      | intro hpos _heq =>
        have hfalse : False := List.not_mem_nil hpos
        cases hfalse
  | cons t rest ih =>
    intro bs σ xs hbs hσ v hv
    cases t with
    | konst c =>
      simp only [instantiateArgs] at hbs hσ
      cases hrsbs : instantiateArgs rest bs with
      | none =>
        simp only [hrsbs] at hbs
        cases hbs
      | some rs =>
        cases hrsss : instantiateArgs rest σ with
        | none =>
          simp only [hrsss] at hσ
          cases hσ
        | some rs' =>
          have hxs : xs = c :: rs := by simpa [hrsbs] using hbs.symm
          have hxs' : xs = c :: rs' := by simpa [hrsss] using hσ.symm
          have hrs : rs = rs' := by
            have hcons : c :: rs = c :: rs' := hxs.symm.trans hxs'
            rw [List.cons.injEq] at hcons
            exact hcons.2
          have hrsss2 : instantiateArgs rest σ = some rs := by
            rw [hrs]
            exact hrsss
          exact ih bs σ rs hrsbs hrsss2 v (by
            cases hv with
            | intro t' ht' =>
              cases ht' with
              | intro hpos heq =>
                cases hpos with
                | head =>
                  have hfalse : False := by cases heq
                  cases hfalse
                | tail b' hrest =>
                  exact ⟨t', hrest, heq⟩)
    | var w =>
      simp only [instantiateArgs] at hbs hσ
      revert hσ hbs
      generalize hlb : lookupB bs w = lvb
      generalize hls : lookupB σ w = lvs
      cases lvb with
      | none =>
        intro hbs hσ
        dsimp at hbs hσ
        cases hbs
      | some val =>
        cases lvs with
        | none =>
          intro hbs hσ
          dsimp at hbs hσ
          cases hσ
        | some val' =>
          intro hbs hσ
          dsimp at hbs hσ
          cases hrsbs : instantiateArgs rest bs with
          | none =>
            simp only [hrsbs] at hbs
            cases hbs
          | some rs =>
            simp only [hrsbs] at hbs
            cases hrsσ : instantiateArgs rest σ with
            | none =>
              simp only [hrsσ] at hσ
              cases hσ
            | some rs' =>
              simp only [hrsσ] at hσ
              have hxs : xs = val :: rs := by simpa using hbs.symm
              have hxs' : xs = val' :: rs' := by simpa using hσ.symm
              have hcons : val :: rs = val' :: rs' := hxs.symm.trans hxs'
              rw [List.cons.injEq] at hcons
              have hvv : val = val' := hcons.1
              cases hv with
              | intro t' ht' =>
                cases ht' with
                | intro hpos heq =>
                  cases hpos with
                  | head =>
                    have hwv : w = v := by simpa using heq
                    have h1 : lookupB bs v = some val := by
                      rw [hwv.symm]
                      exact hlb
                    have h2 : lookupB σ v = some val := by
                      rw [hwv.symm, hls, ← hvv]
                    rw [h1, h2]
                  | tail b' hrest =>
                    have hrs2 : instantiateArgs rest σ = some rs := by
                      rw [hcons.2]
                      exact hrsσ
                    exact ih bs σ rs hrsbs hrs2 v ⟨t', hrest, heq⟩

/-- Under a σ-consistent incoming binding, `bindArgs` succeeds: every
argument position binds (a const against its own value; a var either binds
fresh or was already bound to the same value). -/
theorem bindArgs_exists (as : List Term) :
    ∀ (ts : List String) (bs σ : Binding),
      instantiateArgs as σ = some ts →
      (∀ v, (∃ t ∈ as, t = Term.var v) →
        lookupB bs v = none ∨ lookupB bs v = lookupB σ v) →
      ∃ bs', bindArgs as ts bs = some bs' := by
  induction as with
  | nil =>
    intro ts bs σ hinst _hcons
    have hts : ts = [] := by
      have h0 : instantiateArgs ([] : List Term) σ =
          some ([] : List String) := rfl
      have hsome : some ([] : List String) = some ts := by
        rw [← h0]; exact hinst
      simpa using hsome
    subst hts
    exact ⟨bs, rfl⟩
  | cons a as' ih =>
    intro ts bs σ hinst hcons
    cases a with
    | konst c =>
      simp only [instantiateArgs] at hinst
      cases hrs : instantiateArgs as' σ with
      | none =>
        simp only [hrs] at hinst
        cases hinst
      | some ts' =>
        have hts : ts = c :: ts' := by
          have h1 : some (c :: ts') = some ts := by simpa [hrs] using hinst
          have h2 : c :: ts' = ts := by injection h1
          exact h2.symm
        have hrec := ih ts' bs σ hrs (fun v hv =>
          hcons v (by
            cases hv with
            | intro t ht =>
              cases ht with
              | intro hpos heq =>
                exact ⟨t, List.mem_cons.mpr (Or.inr hpos), heq⟩))
        cases hrec with
        | intro bs' hbs' =>
          refine ⟨bs', ?_⟩
          rw [hts]
          have harg : bindArg (Term.konst c) c bs = some bs := by
            simp [bindArg]
          simp [bindArgs, harg, hbs']
    | var w =>
      simp only [instantiateArgs] at hinst
      revert hinst
      generalize hlwσ : lookupB σ w = lvσ
      intro hinst
      cases lvσ with
      | none =>
        dsimp at hinst
        cases hinst
      | some sval =>
        dsimp at hinst
        cases hrs : instantiateArgs as' σ with
        | none =>
          simp only [hrs] at hinst
          cases hinst
        | some ts' =>
          simp only [hrs] at hinst
          have hts : ts = sval :: ts' := by
            have hcons : some (sval :: ts') = some ts := hinst
            have h2 : sval :: ts' = ts := by injection hcons
            exact h2.symm
          cases hlb : lookupB bs w with
          | none =>
            have harg : bindArg (Term.var w) sval bs = some (bindOne bs w sval) := by
              simp [bindArg, hlb]
            have hrec := ih ts' (bindOne bs w sval) σ hrs (fun v hv => by
              by_cases hvw : v = w
              · right
                have hL : lookupB (bindOne bs w sval) v = some sval := by
                  rw [hvw]
                  exact lookupB_bindOne_self bs w sval
                have hR : lookupB σ v = some sval := by
                  rw [hvw]
                  exact hlwσ
                exact hL.trans hR.symm
              · have hne : lookupB (bindOne bs w sval) v = lookupB bs v :=
                  lookupB_bindOne_ne bs w v sval hvw
                have hv' : ∃ t ∈ Term.var w :: as', t = Term.var v := by
                  cases hv with
                  | intro t ht =>
                    cases ht with
                    | intro hpos heq =>
                      exact ⟨t, List.mem_cons.mpr (Or.inr hpos), heq⟩
                cases hcons v hv' with
                | inl hnone => exact Or.inl (hne.trans hnone)
                | inr heq => exact Or.inr (hne.trans heq))
            cases hrec with
            | intro bs' hbs' =>
              refine ⟨bs', ?_⟩
              rw [hts]
              simp [bindArgs, harg, hbs']
          | some b =>
            have hwcons := hcons w
              ⟨Term.var w, List.mem_cons.mpr (Or.inl rfl), rfl⟩
            have hbval : b = sval := by
              cases hwcons with
              | inl hnone =>
                rw [hlb] at hnone
                cases hnone
              | inr heq =>
                rw [hlb, hlwσ] at heq
                simpa using heq
            have harg : bindArg (Term.var w) sval bs = some bs := by
              have hbb : (b == sval) = true := string_beq_of_eq hbval
              simp [bindArg, hlb, hbb]
            have hrec := ih ts' bs σ hrs (fun v hv => by
              have hv' : ∃ t ∈ Term.var w :: as', t = Term.var v := by
                cases hv with
                | intro t ht =>
                  cases ht with
                  | intro hpos heq =>
                    exact ⟨t, List.mem_cons.mpr (Or.inr hpos), heq⟩
              exact hcons v hv')
            cases hrec with
            | intro bs' hbs' =>
              refine ⟨bs', ?_⟩
              rw [hts]
              simp [bindArgs, harg, hbs']

/-- A σ-consistent binding binds a stored tuple: `bindTuple` succeeds with
a binding that agrees with `σ` on the atom's variables and preserves the
incoming binding outside them. -/
theorem bindTuple_witness (atom : Atom) (f : GFact) (bs σ : Binding)
    (hinst : instantiateHead atom σ = some f.args)
    (hcons : ∀ v, (∃ t ∈ atom.args, t = Term.var v) →
      lookupB bs v = none ∨ lookupB bs v = lookupB σ v) :
    ∃ bs', bindTuple atom f bs = some bs' ∧
      (∀ v, (∃ t ∈ atom.args, t = Term.var v) → lookupB bs' v = lookupB σ v) ∧
      (∀ v, (∀ t ∈ atom.args, t ≠ Term.var v) → lookupB bs' v = lookupB bs v) := by
  have hlen : (f.args.length != atom.args.length) = false := by
    have h := instantiateArgs_length atom.args σ f.args hinst
    simp [h]
  cases hbs : bindArgs atom.args f.args bs with
  | none =>
    have hex := bindArgs_exists atom.args f.args bs σ hinst hcons
    cases hex with
    | intro bs'' hbs'' =>
      rw [hbs''] at hbs
      cases hbs
  | some bs' =>
    have hbt : bindTuple atom f bs = some bs' := by
      simp [bindTuple, hlen, hbs]
    refine ⟨bs', hbt, ?_, ?_⟩
    · intro v hv
      have hti : instantiateHead atom bs' = some f.args :=
        bindTuple_inst atom f bs bs' hbt
      exact instantiateArgs_var_values atom.args bs' σ f.args hti hinst v hv
    · intro v hv
      exact bindArgs_outside atom.args f.args bs bs' hbs v hv

/-! ## Chunk 3: instantiation transfer restricted to the terms' variables -/

/-- **Variable-restricted instantiation transfer.** If `bs` and `σ` agree
on every value `σ` assigns to the variables OCCURRING IN THE TERMS, then
instantiation transfers. (The unrestricted `instantiateArgs_agree` only
needs agreement at the positions the induction actually reads.) -/
theorem instantiateArgs_agree_vars (ts : List Term) (bs σ : Binding)
    (hagree : ∀ v w, (∃ t ∈ ts, t = Term.var v) →
      lookupB bs v = some w → lookupB σ v = some w) :
    ∀ xs, instantiateArgs ts bs = some xs → instantiateArgs ts σ = some xs := by
  induction ts with
  | nil =>
    intro xs h
    have h0 : instantiateArgs ([] : List Term) bs = some ([] : List String) := rfl
    have hsome : some ([] : List String) = some xs := by rw [← h0]; exact h
    have hnil : xs = [] := by simpa using hsome
    subst hnil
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
        have hrsσ : instantiateArgs rest σ = some rs :=
          ih (fun v w hv hw =>
            match hv with
            | ⟨t', hpos, htv⟩ =>
              hagree v w ⟨t', List.mem_cons.mpr (Or.inr hpos), htv⟩ hw)
          rs hrs
        have hxs : xs = c :: rs := by simpa [hrs] using h.symm
        simp only [instantiateArgs, hrsσ, hxs]
        rfl
    | var v =>
      cases hlv : lookupB bs v with
      | none =>
        have hnone : instantiateArgs (Term.var v :: rest) bs = none := by
          simp only [instantiateArgs, hlv]
        rw [hnone] at h
        cases h
      | some val =>
        have hbsv : instantiateArgs (Term.var v :: rest) bs =
            Option.map (fun x => val :: x) (instantiateArgs rest bs) := by
          simp only [instantiateArgs, hlv]
        rw [hbsv] at h
        have hlvσ : lookupB σ v = some val :=
          hagree v val ⟨Term.var v, List.mem_cons.mpr (Or.inl rfl), rfl⟩ hlv
        cases hrs : instantiateArgs rest bs with
        | none =>
          simp only [hrs] at h
          cases h
        | some rs =>
          simp only [hrs] at h
          have hxs : xs = val :: rs := by
            have hred : Option.map (fun x => val :: x) (some rs) = some (val :: rs) := rfl
            rw [hred] at h
            have hxy : val :: rs = xs := by simpa using h
            exact hxy.symm
          have hrsσ : instantiateArgs rest σ = some rs :=
            ih (fun v' w' hv' hw' =>
              match hv' with
              | ⟨t', hpos, htv⟩ =>
                hagree v' w' ⟨t', List.mem_cons.mpr (Or.inr hpos), htv⟩ hw')
            rs hrs
          have hstep1 : instantiateArgs (Term.var v :: rest) σ =
              Option.map (fun x => val :: x) (instantiateArgs rest σ) := by
            simp only [instantiateArgs, hlvσ]
          rw [hstep1, hrsσ]
          rw [hxs]
          rfl

/-! ## Chunk 4: the body join enumerates every stored consequence -/

/-- **The body join finds every stored consequence (the witness
combination).** Under pure-Horn scoping, if every body atom is witnessed
by a stored fact whose arguments are exactly the atom's instance under
`σ`, and the incoming binding is σ-consistent on the body variables,
then `solveBody` enumerates a solution whose binding agrees with `σ` on
the body variables and preserves the incoming binding outside them.
Induction on the body: each step picks the witnessed fact, `bindTuple`
binds it (`bindTuple_witness`), and the induction hypothesis continues
the walk — the composed binding agrees with `σ` on every body variable
(first-binding agreement, later-binding preservation). -/
theorem solveBody_witness :
    ∀ (body : List Atom) (base : List GFact) (σ : Binding),
      (∀ b ∈ body, swrlBuiltinName b.pred = none) →
      (∀ b ∈ body, ∃ f ∈ base, predMatches b.pred f.pred = true ∧
        ∃ args, instantiateHead b σ = some args ∧ f.args = args) →
      ∀ (bs : Binding) (conf : Rat),
        (∀ v, (∃ b ∈ body, ∃ t ∈ b.args, t = Term.var v) →
          lookupB bs v = none ∨ lookupB bs v = lookupB σ v) →
        ∃ sol ∈ solveBody body base bs conf,
          (∀ v, (∃ b ∈ body, ∃ t ∈ b.args, t = Term.var v) →
            lookupB sol.binding v = lookupB σ v) ∧
          (∀ v, (∀ b ∈ body, ∀ t ∈ b.args, t ≠ Term.var v) →
            lookupB sol.binding v = lookupB bs v) := by
  intro body
  induction body with
  | nil =>
    intro base σ _hpure _hwit bs conf _hcons
    refine ⟨⟨bs, conf⟩, ?_, ?_, ?_⟩
    · simp only [solveBody]
      exact List.mem_singleton.mpr rfl
    · intro v hv
      cases hv with
      | intro b hb =>
        cases hb with
        | intro hpos _ =>
          cases hpos
    · intro v _hv
      rfl
  | cons a rest ih =>
    intro base σ hpure hwit bs conf hcons
    have hpureRest : ∀ b ∈ rest, swrlBuiltinName b.pred = none :=
      fun b hb => hpure b (List.mem_cons.mpr (Or.inr hb))
    have hwitRest : ∀ b ∈ rest, ∃ f ∈ base,
        predMatches b.pred f.pred = true ∧
          ∃ args, instantiateHead b σ = some args ∧ f.args = args :=
      fun b hb => hwit b (List.mem_cons.mpr (Or.inr hb))
    cases hwit a (List.mem_cons.mpr (Or.inl rfl)) with
    | intro f hf =>
      cases hf with
      | intro hfm hpmw =>
        cases hpmw with
        | intro hpm hex =>
          cases hex with
          | intro args hinstw =>
            cases hinstw with
              | intro hia hfargs =>
                have hconsA : ∀ v, (∃ t ∈ a.args, t = Term.var v) →
                    lookupB bs v = none ∨ lookupB bs v = lookupB σ v := by
                  intro v hv
                  cases hv with
                  | intro t ht =>
                    cases ht with
                    | intro hpt htv =>
                      exact hcons v ⟨a, List.mem_cons.mpr (Or.inl rfl), t, hpt, htv⟩
                cases bindTuple_witness a f bs σ (by rw [hfargs]; exact hia) hconsA with
                | intro bs₁ hbt =>
                  have hconsRest₁ : ∀ v, (∃ b ∈ rest, ∃ t ∈ b.args, t = Term.var v) →
                      lookupB bs₁ v = none ∨ lookupB bs₁ v = lookupB σ v := by
                    intro v hv
                    by_cases hva : ∃ t ∈ a.args, t = Term.var v
                    · right
                      exact hbt.2.1 v hva
                    · have hpres : lookupB bs₁ v = lookupB bs v :=
                        hbt.2.2 v (fun t ht htv => hva ⟨t, ht, htv⟩)
                      have hbsc : lookupB bs v = none ∨ lookupB bs v = lookupB σ v := by
                        cases hv with
                        | intro b hb =>
                          cases hb with
                          | intro hbin hext =>
                            cases hext with
                            | intro t ht =>
                              cases ht with
                              | intro hpt htv =>
                                exact hcons v
                                  ⟨b, List.mem_cons.mpr (Or.inr hbin), t, hpt, htv⟩
                      cases hbsc with
                      | inl hnone =>
                        left
                        rw [hpres]
                        exact hnone
                      | inr heq =>
                        right
                        rw [hpres]
                        exact heq
                  cases ih base σ hpureRest hwitRest bs₁ (conf * f.conf) hconsRest₁ with
                  | intro sol hsol =>
                    cases hsol with
                    | intro hmem1 hcl =>
                      refine ⟨sol, ?_, ?_, ?_⟩
                      · simp only [solveBody, solveBodyFacts,
                          hpure a (List.mem_cons.mpr (Or.inl rfl))]
                        apply List.mem_flatMap.mpr
                        refine ⟨f, List.mem_filter.mpr ⟨hfm, hpm⟩, ?_⟩
                        rw [hbt.1]
                        exact hmem1
                      · intro v hv
                        by_cases hvr : v ∈ bodyVars rest
                        · have hvrest : ∃ b ∈ rest, ∃ t ∈ b.args, t = Term.var v :=
                            bodyVars_mem.mp hvr
                          exact hcl.1 v hvrest
                        · have hva : ∃ t ∈ a.args, t = Term.var v := by
                            cases hv with
                            | intro b hb =>
                              cases hb with
                              | intro hbin hext =>
                                cases hext with
                                | intro t ht =>
                                  cases ht with
                                  | intro hpt htv =>
                                    cases List.mem_cons.mp hbin with
                                    | inl hbeq =>
                                      subst hbeq
                                      exact ⟨t, hpt, htv⟩
                                    | inr hmem =>
                                      exfalso
                                      exact hvr (bodyVars_mem.mpr ⟨b, hmem, t, hpt, htv⟩)
                          have hnotrest : ∀ b ∈ rest, ∀ t ∈ b.args, t ≠ Term.var v :=
                            fun b hb t ht htv => hvr (bodyVars_mem.mpr ⟨b, hb, t, ht, htv⟩)
                          have h1 : lookupB sol.binding v = lookupB bs₁ v :=
                            hcl.2 v hnotrest
                          have h2 : lookupB bs₁ v = lookupB σ v := hbt.2.1 v hva
                          exact h1.trans h2
                      · intro v hv
                        have hrest : ∀ b ∈ rest, ∀ t ∈ b.args, t ≠ Term.var v :=
                          fun b hb t ht htv => hv b (List.mem_cons.mpr (Or.inr hb)) t ht htv
                        have h1 : lookupB sol.binding v = lookupB bs₁ v :=
                          hcl.2 v hrest
                        have ha : ∀ t ∈ a.args, t ≠ Term.var v :=
                          fun t ht htv =>
                            hv a (List.mem_cons.mpr (Or.inl rfl)) t ht htv
                        have h2 : lookupB bs₁ v = lookupB bs v := hbt.2.2 v ha
                        exact h1.trans h2

/-! ## Chunk 5: under the IRI scoping, predicate identification is the identity -/

/-- **IRI scoping collapses `predMatches`.** An IRI rule predicate
(`p.startsWith "<"`) never matches through the local-name branch (that
branch is guarded by `!p.startsWith "<"`), so `predMatches p q` with `p`
an IRI forces `p == q`. -/
theorem predMatches_iri {p q : String} (hir : p.startsWith "<" = true)
    (h : predMatches p q = true) : p = q := by
  have hz : predMatches p q = (p == q) := by
    dsimp only [predMatches]
    have hneg : (!p.startsWith "<" && localName q == p) = false := by
      rw [hir]
      cases (localName q == p) <;> rfl
    rw [hneg]
    cases (p == q) <;> rfl
  rw [hz] at h
  exact string_eq_of_beq h

/-! ## Chunk 6: the no-change contract reads as stored-ness -/

/-- **The `addFact` no-change contract, stored-ness reading.** When
`add_fact` reports no change, the fact's key is already in the state: a
new membership always reports `true`, and an existing membership that
stays under the raise gate returns the state verbatim. -/
theorem addFact_false_stored {st : FactState} {pred : String}
    {args : List String} {conf : Rat} {origin : Bool}
    (h : addFact st pred args conf origin = (st, false)) :
    stateHolds st ⟨pred, args⟩ := by
  cases hf : findFact st pred args with
  | none =>
    have hz : addFact st pred args conf origin =
        (addFactNew st pred args conf origin, true) := by
      simp [addFact, hf]
    rw [hz] at h
    have := congrArg Prod.snd h
    cases this
  | some old =>
    simp only [addFact, hf, addFactRaised] at h
    split at h
    · -- a raised confidence reports `true`
      have := congrArg Prod.snd h
      cases this
    · -- the merge stayed under the gate: the found fact IS the key
      have hspec := findFact_spec hf
      refine ⟨old, hspec.1, ?_⟩
      have h1 : factKey old = (⟨old.pred, old.args⟩ : GAtom) := rfl
      rw [h1, hspec.2.1, hspec.2.2]

/-- The solution fold reports no change ⇒ every solution's step reports
no change and the state is returned verbatim (induction on the solution
list; the changed flag never resets). -/
theorem applySolutions_foldl_false :
    ∀ (sols : List Solution) (st : FactState) (rule : Rule) (ch0 : Bool)
      (st2 : FactState),
      sols.foldl
          (fun (acc : FactState × Bool) sol =>
            let (stAcc, chAcc) := acc
            let (s2, c2) := applySolutionStep stAcc sol rule
            (s2, chAcc ∨ c2))
          (st, ch0) = (st2, false) →
      st2 = st ∧ ch0 = false ∧
        ∀ sol ∈ sols, applySolutionStep st sol rule = (st, false) := by
  intro sols
  induction sols with
  | nil =>
    intro st rule ch0 st2 h
    have hz : ([] : List Solution).foldl
        (fun (acc : FactState × Bool) sol =>
          let (stAcc, chAcc) := acc
          let (s2, c2) := applySolutionStep stAcc sol rule
          (s2, chAcc ∨ c2))
        (st, ch0) = (st, ch0) := by rfl
    rw [hz] at h
    refine ⟨(congrArg Prod.fst h).symm, congrArg Prod.snd h, ?_⟩
    intro sol hsol
    cases hsol
  | cons sol rest ih =>
    intro st rule ch0 st2 h
    have hcons : (sol :: rest).foldl
        (fun (acc : FactState × Bool) s =>
          let (stAcc, chAcc) := acc
          let (s2, c2) := applySolutionStep stAcc s rule
          (s2, chAcc ∨ c2))
        (st, ch0) =
        rest.foldl
          (fun (acc : FactState × Bool) s =>
            let (stAcc, chAcc) := acc
            let (s2, c2) := applySolutionStep stAcc s rule
            (s2, chAcc ∨ c2))
          ((applySolutionStep st sol rule).1,
           (ch0 ∨ (applySolutionStep st sol rule).2 : Bool)) := by rfl
    rw [hcons] at h
    have href := ih (applySolutionStep st sol rule).1 rule
      (ch0 ∨ (applySolutionStep st sol rule).2) st2 h
    have hor := bool_or_false_right href.2.1
    have hst : (applySolutionStep st sol rule).1 = st :=
      applySolutionStep_false_state hor.2
    have hstepfull : applySolutionStep st sol rule = (st, false) := by
      have heta : applySolutionStep st sol rule =
          ((applySolutionStep st sol rule).1,
           (applySolutionStep st sol rule).2) := rfl
      rw [heta, hst, hor.2]
    refine ⟨href.1.trans hst, hor.1, ?_⟩
    intro s hs
    cases List.mem_cons.mp hs with
    | inl hseq =>
      rw [hseq]
      exact hstepfull
    | inr hmem =>
      have hrest := href.2.2 s hmem
      rw [hst] at hrest
      exact hrest

/-- One rule application reports no change ⇒ every body solution's step
reports no change on the unchanged state. -/
theorem applyRule_false_perSolution (st : FactState) (rule : Rule)
    (h : applyRule st rule = (st, false)) :
    ∀ sol ∈ solveBody rule.body st.facts [] 1,
      applySolutionStep st sol rule = (st, false) := by
  have hrule : applyRule st rule =
      (solveBody rule.body st.facts [] 1).foldl
        (fun (acc : FactState × Bool) sol =>
          let (stAcc, chAcc) := acc
          let (s2, c2) := applySolutionStep stAcc sol rule
          (s2, chAcc ∨ c2))
        (st, false) := rfl
  rw [hrule] at h
  exact (applySolutions_foldl_false (solveBody rule.body st.facts [] 1) st rule
    false st h).2.2

/-- The head fold reports no change ⇒ every head atom's application
reports no change (induction on the head list). -/
theorem applyHeads_foldl_false :
    ∀ (heads : List Atom) (st : FactState) (σ : Binding) (conf : Rat)
      (ch0 : Bool) (st2 : FactState),
      heads.foldl
          (fun (acc : FactState × Bool) h =>
            let (stAcc, chAcc) := acc
            let (s2, c2) := applyHead stAcc h σ conf
            (s2, chAcc ∨ c2))
          (st, ch0) = (st2, false) →
      st2 = st ∧ ch0 = false ∧
        ∀ h ∈ heads, applyHead st h σ conf = (st, false) := by
  intro heads
  induction heads with
  | nil =>
    intro st σ conf ch0 st2 h
    have hz : ([] : List Atom).foldl
        (fun (acc : FactState × Bool) h =>
          let (stAcc, chAcc) := acc
          let (s2, c2) := applyHead stAcc h σ conf
          (s2, chAcc ∨ c2))
        (st, ch0) = (st, ch0) := by rfl
    rw [hz] at h
    refine ⟨(congrArg Prod.fst h).symm, congrArg Prod.snd h, ?_⟩
    intro h' hh
    cases hh
  | cons h rest ih =>
    intro st σ conf ch0 st2 hf
    have hcons : (h :: rest).foldl
        (fun (acc : FactState × Bool) hh =>
          let (stAcc, chAcc) := acc
          let (s2, c2) := applyHead stAcc hh σ conf
          (s2, chAcc ∨ c2))
        (st, ch0) =
        rest.foldl
          (fun (acc : FactState × Bool) hh =>
            let (stAcc, chAcc) := acc
            let (s2, c2) := applyHead stAcc hh σ conf
            (s2, chAcc ∨ c2))
          ((applyHead st h σ conf).1,
           (ch0 ∨ (applyHead st h σ conf).2 : Bool)) := by rfl
    rw [hcons] at hf
    have href := ih (applyHead st h σ conf).1 σ conf
      (ch0 ∨ (applyHead st h σ conf).2) st2 hf
    have hor := bool_or_false_right href.2.1
    have hst : (applyHead st h σ conf).1 = st :=
      applyHead_false_state hor.2
    have hheadfull : applyHead st h σ conf = (st, false) := by
      have heta : applyHead st h σ conf =
          ((applyHead st h σ conf).1, (applyHead st h σ conf).2) := rfl
      rw [heta, hst, hor.2]
    refine ⟨href.1.trans hst, hor.1, ?_⟩
    intro h' hh
    cases List.mem_cons.mp hh with
    | inl hseq =>
      rw [hseq]
      exact hheadfull
    | inr hmem =>
      have hrest := href.2.2 h' hmem
      rw [hst] at hrest
      exact hrest

/-- **An instantiable head that reports no change was ALREADY stored.** -/
theorem applyHead_false_stored {st : FactState} {h : Atom} {σ : Binding}
    {conf : Rat} {args : List String}
    (hinst : instantiateHead h σ = some args)
    (hch : applyHead st h σ conf = (st, false)) :
    stateHolds st ⟨h.pred, args⟩ := by
  have hz : applyHead st h σ conf = addFact st h.pred args conf true := by
    simp [applyHead, hinst]
  rw [hz] at hch
  exact addFact_false_stored hch

/-! ## Chunk 7: the completed run's final state is closed -/

/-- **The fixpoint state is semantically closed.** If every rule applied
to the state reports no change (the fixpoint contract, R757.5), then
every rule instance whose body atoms' `σ`-instances are STORED has its
head `σ`-instance stored: the body join enumerates the witness
combination of the stored instances (`solveBody_witness`), the solution's
step would store the head instance, and the no-change contract says the
state did not move — so the instance was already there. Range
restriction carries the head variables through the body agreement. -/
theorem fixpointState_closed (S : FactState) (rules : Program)
    (hwf : ∀ r ∈ rules, rangeRestricted r)
    (hfix : ∀ r ∈ rules, applyRule S r = (S, false))
    (hpure : pureHorn rules) :
    ∀ r ∈ rules, ∀ σ : Binding,
      (∀ b ∈ r.body, ∃ args, instantiateHead b σ = some args ∧
        stateHolds S ⟨b.pred, args⟩) →
      ∀ h ∈ r.head, ∀ args, instantiateHead h σ = some args →
        stateHolds S ⟨h.pred, args⟩ := by
  intro r hr σ hbody h hmem args hinst
  have hpureBody : ∀ b ∈ r.body, swrlBuiltinName b.pred = none :=
    fun b hb => hpure r hr b hb
  have hwit : ∀ b ∈ r.body, ∃ f ∈ S.facts,
      predMatches b.pred f.pred = true ∧
        ∃ args', instantiateHead b σ = some args' ∧ f.args = args' := by
    intro b hb
    cases hbody b hb with
    | intro args hrest =>
      cases hrest with
      | intro hia hsh =>
        dsimp only [stateHolds] at hsh
        cases hsh with
        | intro f hf =>
          cases hf with
          | intro hfm hkey =>
            refine ⟨f, hfm, ?_, args, hia, ?_⟩
            · have hp : f.pred = b.pred :=
                congrArg (fun g => g.pred) hkey
              rw [hp]
              exact predMatches_self b.pred
            · exact congrArg (fun g => g.args) hkey
  cases solveBody_witness r.body S.facts σ hpureBody hwit [] 1
      (fun v _ => Or.inl rfl) with
  | intro sol hsol =>
    cases hsol with
    | intro hmemsol hcl =>
      have hstep : applySolutionStep S sol r = (S, false) :=
        applyRule_false_perSolution S r (hfix r hr) sol hmemsol
      have hinstSol : instantiateHead h sol.binding = some args := by
        have hrest : ∀ v w, (∃ t ∈ h.args, t = Term.var v) →
            lookupB σ v = some w → lookupB sol.binding v = some w := by
          intro v w hv hw
          have hvb : ∃ b ∈ r.body, ∃ t ∈ b.args, t = Term.var v := by
            cases hv with
            | intro t ht =>
              cases ht with
              | intro hpt htv =>
                exact bodyVars_mem.mp (hwf r hr h hmem t hpt v htv)
          have heq : lookupB sol.binding v = lookupB σ v := hcl.1 v hvb
          rw [heq]
          exact hw
        exact instantiateArgs_agree_vars h.args σ sol.binding hrest args hinst
      have hheads : r.head.foldl
          (fun (acc : FactState × Bool) hh =>
            let (stAcc, chAcc) := acc
            let (s2, c2) := applyHead stAcc hh sol.binding
              (clampConf (r.conf * sol.conf))
            (s2, chAcc ∨ c2))
          (S, false) = (S, false) := by
        have h1 : applySolutionStep S sol r =
            r.head.foldl
              (fun (acc : FactState × Bool) hh =>
                let (stAcc, chAcc) := acc
                let (s2, c2) := applyHead stAcc hh sol.binding
                  (clampConf (r.conf * sol.conf))
                (s2, chAcc ∨ c2))
              (S, false) := rfl
        rw [← h1]
        exact hstep
      have hperHead := applyHeads_foldl_false r.head S sol.binding
        (clampConf (r.conf * sol.conf)) false S hheads
      exact applyHead_false_stored hinstSol (hperHead.2.2 h hmem)

/-! ## Chunk 8: the equivalence theorem -/

/-- **R757.7 — the interactive reasoning path matches the reference
semantics.** For a range-restricted, pure-Horn program whose rule
predicates are IRIs, over the asserted premises: when the bounded run
COMPLETES, an atom with an IRI predicate is a logical consequence of
the premises and the program (the reference semantics) IF AND ONLY IF
the run's final state stores it (the engine's answer).

Direction 2 (semantics ⊆ engine) is the content of this file: every
consequence with an IRI predicate is stored, proved by induction on the
consequence relation through the evaluator's own enumeration
(`solveBody_witness`) and the fixpoint contract (R757.5). Direction 1
(engine ⊆ semantics) is `rules_are_sound` (R757.3): every stored fact is
a consequence. The IRI scoping is mathematically necessary (module
docs): the consequence relation's `rename` constructor derives
BARE-predicate atoms the engine's fact list never states. -/
theorem reasoning_matches_reference_semantics (base : List GFact)
    (rules : Program) (maxSteps : Nat)
    (hwf : ∀ r ∈ rules, rangeRestricted r)
    (hpure : pureHorn rules)
    (hiris : predsAreIRIs rules)
    (hcomp : (runBounded base rules maxSteps).complete = true) :
    ∀ a, a.pred.startsWith "<" = true →
      (Derives base rules a ↔
        stateHolds (resultState (runBounded base rules maxSteps)) a) := by
  have hclosed : ∀ r ∈ rules, ∀ σ : Binding,
      (∀ b ∈ r.body, ∃ args, instantiateHead b σ = some args ∧
        stateHolds (resultState (runBounded base rules maxSteps)) ⟨b.pred, args⟩) →
      ∀ h ∈ r.head, ∀ args, instantiateHead h σ = some args →
        stateHolds (resultState (runBounded base rules maxSteps)) ⟨h.pred, args⟩ :=
    fixpointState_closed (resultState (runBounded base rules maxSteps)) rules hwf
      (runBounded_complete_is_fixpoint base rules maxSteps hcomp) hpure
  intro a hir
  constructor
  · -- semantics ⊆ engine: induction on the consequence relation
    intro hD
    refine Derives.rec
      (motive_1 := fun a _ => a.pred.startsWith "<" = true →
        stateHolds (resultState (runBounded base rules maxSteps)) a)
      (motive_2 := fun b σB _h => swrlBuiltinName b.pred = none →
        b.pred.startsWith "<" = true →
        ∀ args', instantiateHead b σB = some args' →
          stateHolds (resultState (runBounded base rules maxSteps)) ⟨b.pred, args'⟩)
      ?premise ?rule ?rename ?fact ?builtin hD hir
    · -- premise: the seed stores every asserted atom, and the run never
      -- drops a stored key (runGo_facts_superset)
      intro a₁ hmem _hir'
      have hmap : ∃ f ∈ base, factKey f = a₁ := List.mem_map.mp hmem
      cases hmap with
      | intro f hf =>
        cases hf with
        | intro hfm hfeq =>
          have hseed : stateHolds (seedState base) (factKey f) :=
            seedState_stateHolds_of_mem hfm
          have hsur := runGo_facts_superset maxSteps maxSteps (seedState base)
            0 0 rules f hseed
          cases hsur with
          | intro g hgm =>
            cases hgm with
            | intro hmemg hkeyg =>
              refine ⟨g, hmemg, hkeyg.trans hfeq⟩
    · -- rule: the completed run's state is closed under every rule
      -- (fixpointState_closed, via the fixpoint contract R757.5); the
      -- body instances are stored by the induction hypothesis
      intro a₁ r σ hwf' hr hbody h hmem hpred hinst ih
      have hbodyS : ∀ b ∈ r.body, ∃ args,
          instantiateHead b σ = some args ∧
            stateHolds (resultState (runBounded base rules maxSteps))
              ⟨b.pred, args⟩ := by
        intro b hb
        cases hbody b hb with
        | fact _hnb args' hinst' _hD =>
          refine ⟨args', hinst', ?_⟩
          exact ih b hb (hpure r hr b hb)
            (hiris r hr b (List.mem_append.mpr (Or.inr hb))) args' hinst'
        | builtin n hbn _hfires =>
          exfalso
          have hc : (none : Option String) = some n :=
            (hpure r hr b hb).symm.trans hbn
          cases hc
      have hres : stateHolds (resultState (runBounded base rules maxSteps))
          (⟨h.pred, a₁.args⟩ : GAtom) :=
        hclosed r hr σ hbodyS h hmem a₁.args hinst
      rw [hpred] at hres
      exact fun _ => hres
    · -- rename: under IRI scoping `predMatches` is the identity
      -- (predMatches_iri), so the renamed atom IS the derived atom
      intro a₁ q hD' hpm ih hir'
      have hpq : a₁.pred = q := predMatches_iri hir' hpm
      subst hpq
      exact ih hir'
    · -- fact: the induction hypothesis already stores the body instance,
      -- and two instantiation results of the same atom coincide
      intro b' σ' hnb args hinst hD' ih _hnb' hir' args' hinst'
      have hhold : stateHolds (resultState (runBounded base rules maxSteps))
          ⟨b'.pred, args⟩ := ih hir'
      have harg : args = args' :=
        Option.some.inj (hinst.symm.trans hinst')
      rw [← harg]
      exact hhold
    · -- builtin: pure-Horn programs have no built-ins to fire
      intro b' σ' n hbn _hfires hnb'
      have hc : (some n : Option String) = none := hbn.symm.trans hnb'
      cases hc
  · -- engine ⊆ semantics: `rules_are_sound` (R757.3)
    intro hS
    dsimp only [stateHolds] at hS
    cases hS with
    | intro f hf =>
      cases hf with
      | intro hfm hkey =>
        have hD := rules_are_sound base rules maxSteps hwf
          (pureHorn_filterScoped hpure) f hfm
        rw [← hkey]
        exact hD

end ReasonerModel
