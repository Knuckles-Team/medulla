import models.reasoning_soundness

/-!
# Fixpoint termination (MEDULLA-FEDERATED-QUERY-R757.5)

The engine's `run` (engine.rs) loops rounds, touching every rule once per
round with one step counted per touch, checking `stats.steps >= max_steps`
BEFORE every touch (the budget is global across rounds), and re-canonicalising
between rounds only when any union happened (inert here: the union-find
overlay is refused by name). The model mirrors that exactly
(`applyRoundGo`/`runGo` in `reasoning_language.lean`).

This file proves the termination content of the row:

* **safety bound**: a bounded run never exceeds its budget
  (`runBounded_steps_le`);
* **bound honesty**: an incomplete report always means the budget was hit
  (`runBounded_incomplete_hits_bound`) — the engine never claims
  `complete = false` for a fixpoint it reached;
* **fixpoint correctness**: a complete report is a genuine fixpoint — no
  rule can add anything to the final state
  (`runBounded_complete_is_fixpoint`), via the round-level
  `round_no_change_is_fixpoint` and the `addFact` no-change contract;
* **totality**: `runGo` is defined by structural recursion on the round
  counter, so the model's fixpoint computation always terminates
  (`runGo_terminates` — honest statement: a total functional model has no
  partiality to eliminate; the operational content is the three theorems
  above).

What is deliberately NOT claimed: a bound on the NUMBER of rounds by
`|Herbrand base| + 1`. Producer built-ins (e.g. `swrlb:add`) can grow the
value space without bound, so the Herbrand base can be infinite and a
non-terminating-in-spirit program is modelled honestly as a run that
exhausts `max_steps` and reports `complete = false` — which is exactly
what the engine does (the planted bound test is such a program).
-/

namespace ReasonerModel

/-! ## Bool hygiene: `∨` on the changed flag -/

/-- `a ∨ b = false` forces both to be false (the changed flag is a
`Bool.or`, never a Prop disjunction). -/
theorem bool_or_false_right {a b : Bool} (h : (a ∨ b : Bool) = false) :
    a = false ∧ b = false := by
  cases a with
  | true =>
    have htrue : (true ∨ b : Bool) = true := by cases b <;> rfl
    rw [htrue] at h
    cases h
  | false =>
    have hright : (false ∨ b : Bool) = b := by cases b <;> rfl
    rw [hright] at h
    exact ⟨rfl, h⟩

/-! ## The `addFact` no-change contract -/

/-- **The `addFact` contract (engine.rs).** When `add_fact` reports no
change, the state is returned verbatim: nothing was inserted and the
confidence did not rise through the raise gate. -/
theorem addFact_false_state {st : FactState} {pred : String} {args : List String}
    {conf : Rat} {origin : Bool} {st' : FactState}
    (h : addFact st pred args conf origin = (st', false)) : st' = st := by
  cases hf : findFact st pred args with
  | none =>
    -- new membership always reports `true`
    simp only [addFact, hf] at h
    have := congrArg Prod.snd h
    cases this
  | some old =>
    simp only [addFact, hf, addFactRaised] at h
    split at h
    · -- a raised confidence reports `true`
      have := congrArg Prod.snd h
      cases this
    · -- a merge below the raise gate returns the state verbatim
      exact (congrArg Prod.fst h).symm

/-- One head atom under a binding reports no change ⇒ the state is
returned verbatim (an uninstantiable head is `(st, false)` by definition;
an instantiable one goes through `addFact`). -/
theorem applyHead_false_state {st : FactState} {h : Atom} {σ : Binding} {conf : Rat}
    (hch : (applyHead st h σ conf).2 = false) :
    (applyHead st h σ conf).1 = st := by
  cases hinst : instantiateHead h σ with
  | none =>
    simp [applyHead, hinst]
  | some args =>
    have hz : applyHead st h σ conf = addFact st h.pred args conf true := by
      simp [applyHead, hinst]
    have hch' : (addFact st h.pred args conf true).2 = false := by
      rw [← hz]
      exact hch
    have hfake : addFact st h.pred args conf true =
        ((addFact st h.pred args conf true).1, false) := by
      have heta : addFact st h.pred args conf true =
          ((addFact st h.pred args conf true).1,
           (addFact st h.pred args conf true).2) := rfl
      rw [heta, hch']
    have h1 : (addFact st h.pred args conf true).1 = st :=
      addFact_false_state hfake
    rw [hz, h1]

/-! ## The head fold: no change ⇒ nothing moved -/

/-- Every head atom of a rule reports no change ⇒ the fold's state is
returned verbatim (induction on the head list, generalising the incoming
state and changed flag). -/
theorem applyHeads_fold_unchanged :
    ∀ (heads : List Atom) (st : FactState) (σ : Binding) (conf : Rat)
      (ch0 : Bool) (st2 : FactState),
      heads.foldl
          (fun (acc : FactState × Bool) h =>
            let (stAcc, chAcc) := acc
            let (s2, c2) := applyHead stAcc h σ conf
            (s2, chAcc ∨ c2))
          (st, ch0) = (st2, false) →
      st2 = st ∧ ch0 = false := by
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
    exact ⟨(congrArg Prod.fst h).symm, congrArg Prod.snd h⟩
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
    have ihres := ih (applyHead st h σ conf).1 σ conf
      ((ch0 ∨ (applyHead st h σ conf).2 : Bool)) st2 hf
    have hor := bool_or_false_right ihres.2
    have hhead : (applyHead st h σ conf).1 = st :=
      applyHead_false_state hor.2
    exact ⟨ihres.1.trans hhead, hor.1⟩

/-! ## The solution fold: no change ⇒ nothing moved -/

/-- One solution's contribution reports no change ⇒ the state is returned
verbatim (it is an `applyHeads` fold). -/
theorem applySolutionStep_false_state {st : FactState} {sol : Solution} {rule : Rule}
    (hch : (applySolutionStep st sol rule).2 = false) :
    (applySolutionStep st sol rule).1 = st := by
  have hfold : rule.head.foldl
      (fun (acc : FactState × Bool) h =>
        let (stAcc, chAcc) := acc
        let (s2, c2) := applyHead stAcc h sol.binding (clampConf (rule.conf * sol.conf))
        (s2, chAcc ∨ c2))
      (st, false) = ((applySolutionStep st sol rule).1, false) := by
    have h1 : rule.head.foldl
        (fun (acc : FactState × Bool) h =>
          let (stAcc, chAcc) := acc
          let (s2, c2) := applyHead stAcc h sol.binding (clampConf (rule.conf * sol.conf))
          (s2, chAcc ∨ c2))
        (st, false) = applySolutionStep st sol rule := by rfl
    rw [h1]
    have heta : applySolutionStep st sol rule =
        ((applySolutionStep st sol rule).1,
         (applySolutionStep st sol rule).2) := rfl
    rw [heta, hch]
  exact (applyHeads_fold_unchanged rule.head st sol.binding
    (clampConf (rule.conf * sol.conf)) false (applySolutionStep st sol rule).1 hfold).1

/-- Every body solution reports no change ⇒ the fold's state is returned
verbatim (induction on the solution list, generalising the incoming state
and changed flag). -/
theorem applySolutions_fold_unchanged :
    ∀ (sols : List Solution) (st : FactState) (rule : Rule) (ch0 : Bool)
      (st2 : FactState),
      sols.foldl
          (fun (acc : FactState × Bool) sol =>
            let (stAcc, chAcc) := acc
            let (s2, c2) := applySolutionStep stAcc sol rule
            (s2, chAcc ∨ c2))
          (st, ch0) = (st2, false) →
      st2 = st ∧ ch0 = false := by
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
    exact ⟨(congrArg Prod.fst h).symm, congrArg Prod.snd h⟩
  | cons sol rest ih =>
    intro st rule ch0 st2 hf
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
    rw [hcons] at hf
    have ihres := ih (applySolutionStep st sol rule).1 rule
      ((ch0 ∨ (applySolutionStep st sol rule).2 : Bool)) st2 hf
    have hor := bool_or_false_right ihres.2
    have hstep : (applySolutionStep st sol rule).1 = st :=
      applySolutionStep_false_state hor.2
    exact ⟨ihres.1.trans hstep, hor.1⟩

/-- **The rule-level no-change contract.** A rule application that reports
no change returns the state verbatim. -/
theorem applyRule_false_state (st : FactState) (rule : Rule)
    (hch : (applyRule st rule).2 = false) : (applyRule st rule).1 = st := by
  have hfold : applySolutions st (solveBody rule.body st.facts [] 1) rule =
      ((applyRule st rule).1, false) := by
    have h1 : applySolutions st (solveBody rule.body st.facts [] 1) rule =
        applyRule st rule := by rfl
    rw [h1]
    have heta : applyRule st rule =
        ((applyRule st rule).1, (applyRule st rule).2) := rfl
    rw [heta, hch]
  exact (applySolutions_fold_unchanged (solveBody rule.body st.facts [] 1) st rule false
    (applyRule st rule).1 hfold).1

/-! ## The rule-loop fold: steps, changed flag, bound hit -/

/-- The step counter never decreases inside a round fold. -/
theorem applyRoundGo_steps_ge (maxSteps : Nat) :
    ∀ (rs : Program) (st : FactState) (steps fired : Nat) (changed0 : Bool)
      (st2 : FactState) (steps2 fired2 : Nat) (changed2 hit : Bool),
      applyRoundGo maxSteps rs st steps fired changed0 = (st2, steps2, fired2, changed2, hit) →
      steps2 ≥ steps := by
  intro rs
  induction rs with
  | nil =>
    intro st steps fired changed0 st2 steps2 fired2 changed2 hit h
    have hz : applyRoundGo maxSteps [] st steps fired changed0 =
        (st, steps, fired, changed0, false) := by rfl
    rw [hz] at h
    have := congrArg (fun t => t.2.1) h
    simp at this
    omega
  | cons r rest ih =>
    intro st steps fired changed0 st2 steps2 fired2 changed2 hit h
    have hres : applyRoundGo maxSteps (r :: rest) st steps fired changed0 =
        if steps ≥ maxSteps then
          (st, steps, fired, changed0, true)
        else
          (let (stx, ch) := applyRule st r
           applyRoundGo maxSteps rest stx (steps + 1)
             (if ch then fired + 1 else fired) (changed0 ∨ ch)) := by rfl
    rw [hres] at h
    split at h
    · have := congrArg (fun t => t.2.1) h
      simp at this
      omega
    · dsimp only at h
      have := ih (applyRule st r).1 (steps + 1)
        (if (applyRule st r).2 then fired + 1 else fired)
        (changed0 ∨ (applyRule st r).2) st2 steps2 fired2 changed2 hit h
      omega

/-- The changed flag never resets to false inside a round fold: once a
rule has fired, every later view of the round still reports `true`. -/
theorem applyRoundGo_changed_mono (maxSteps : Nat) :
    ∀ (rs : Program) (st : FactState) (steps fired : Nat) (changed0 : Bool)
      (st2 : FactState) (steps2 fired2 : Nat) (changed2 hit : Bool),
      applyRoundGo maxSteps rs st steps fired changed0 = (st2, steps2, fired2, changed2, hit) →
      changed0 = true → changed2 = true := by
  intro rs
  induction rs with
  | nil =>
    intro st steps fired changed0 st2 steps2 fired2 changed2 hit h hc0
    have hz : applyRoundGo maxSteps [] st steps fired changed0 =
        (st, steps, fired, changed0, false) := by rfl
    rw [hz] at h
    have := congrArg (fun t => t.2.2.2.1) h
    simp at this
    rw [← this]
    exact hc0
  | cons r rest ih =>
    intro st steps fired changed0 st2 steps2 fired2 changed2 hit h hc0
    have hres : applyRoundGo maxSteps (r :: rest) st steps fired changed0 =
        if steps ≥ maxSteps then
          (st, steps, fired, changed0, true)
        else
          (let (stx, ch) := applyRule st r
           applyRoundGo maxSteps rest stx (steps + 1)
             (if ch then fired + 1 else fired) (changed0 ∨ ch)) := by rfl
    rw [hres] at h
    split at h
    · have := congrArg (fun t => t.2.2.2.1) h
      simp at this
      rw [← this]
      exact hc0
    · dsimp only at h
      have hchained : (changed0 ∨ (applyRule st r).2 : Bool) = true := by
        rw [hc0]
        cases hb : (applyRule st r).2 with
        | true => rfl
        | false => rfl
      exact ih (applyRule st r).1 (steps + 1)
        (if (applyRule st r).2 then fired + 1 else fired)
        (changed0 ∨ (applyRule st r).2) st2 steps2 fired2 changed2 hit h hchained

/-- When the bound stops a round fold, the fold has already reached the
budget: the check `steps ≥ maxSteps` fires before the touch, and steps
only grow. -/
theorem applyRoundGo_hit_bound (maxSteps : Nat) :
    ∀ (rs : Program) (st : FactState) (steps fired : Nat) (changed0 : Bool)
      (st2 : FactState) (steps2 fired2 : Nat) (changed2 : Bool),
      applyRoundGo maxSteps rs st steps fired changed0 = (st2, steps2, fired2, changed2, true) →
      steps2 ≥ maxSteps := by
  intro rs
  induction rs with
  | nil =>
    intro st steps fired changed0 st2 steps2 fired2 changed2 h
    have hz : applyRoundGo maxSteps [] st steps fired changed0 =
        (st, steps, fired, changed0, false) := by rfl
    rw [hz] at h
    have := congrArg (fun t => t.2.2.2.2) h
    simp at this
  | cons r rest ih =>
    intro st steps fired changed0 st2 steps2 fired2 changed2 h
    have hres : applyRoundGo maxSteps (r :: rest) st steps fired changed0 =
        if steps ≥ maxSteps then
          (st, steps, fired, changed0, true)
        else
          (let (stx, ch) := applyRule st r
           applyRoundGo maxSteps rest stx (steps + 1)
             (if ch then fired + 1 else fired) (changed0 ∨ ch)) := by rfl
    rw [hres] at h
    split at h
    · have := congrArg (fun t => t.2.1) h
      simp at this
      omega
    · dsimp only at h
      exact ih (applyRule st r).1 (steps + 1)
        (if (applyRule st r).2 then fired + 1 else fired)
        (changed0 ∨ (applyRule st r).2) st2 steps2 fired2 changed2 h

/-- **Safety bound, round level.** A round fold starting under the budget
never ends over it: the engine checks `steps ≥ max_steps` BEFORE every
touch, so a touch only happens while `steps < maxSteps`. -/
theorem applyRoundGo_steps_le (maxSteps : Nat) :
    ∀ (rs : Program) (st : FactState) (steps fired : Nat) (changed0 : Bool)
      (st2 : FactState) (steps2 fired2 : Nat) (changed2 hit : Bool),
      steps ≤ maxSteps →
      applyRoundGo maxSteps rs st steps fired changed0 = (st2, steps2, fired2, changed2, hit) →
      steps2 ≤ maxSteps := by
  intro rs
  induction rs with
  | nil =>
    intro st steps fired changed0 st2 steps2 fired2 changed2 hit hle h
    have hz : applyRoundGo maxSteps [] st steps fired changed0 =
        (st, steps, fired, changed0, false) := by rfl
    rw [hz] at h
    have := congrArg (fun t => t.2.1) h
    simp at this
    omega
  | cons r rest ih =>
    intro st steps fired changed0 st2 steps2 fired2 changed2 hit hle h
    have hres : applyRoundGo maxSteps (r :: rest) st steps fired changed0 =
        if steps ≥ maxSteps then
          (st, steps, fired, changed0, true)
        else
          (let (stx, ch) := applyRule st r
           applyRoundGo maxSteps rest stx (steps + 1)
             (if ch then fired + 1 else fired) (changed0 ∨ ch)) := by rfl
    rw [hres] at h
    split at h
    · have := congrArg (fun t => t.2.1) h
      simp at this
      omega
    · dsimp only at h
      have hle2 : steps + 1 ≤ maxSteps := by omega
      exact ih (applyRule st r).1 (steps + 1)
        (if (applyRule st r).2 then fired + 1 else fired)
        (changed0 ∨ (applyRule st r).2) st2 steps2 fired2 changed2 hit hle2 h

/-! ## A completed round either fired something or changed nothing -/

/-- In a round fold that reports no bound hit and `changed = true`, at
least one rule was touched: the step counter grew by at least one — unless
the incoming changed flag was already true (the empty-program carry). -/
theorem applyRoundGo_changed_touches (maxSteps : Nat) :
    ∀ (rs : Program) (st : FactState) (steps fired : Nat) (changed0 : Bool)
      (st2 : FactState) (steps2 fired2 : Nat),
      applyRoundGo maxSteps rs st steps fired changed0 = (st2, steps2, fired2, true, false) →
      changed0 = true ∨ steps2 ≥ steps + 1 := by
  intro rs
  induction rs with
  | nil =>
    intro st steps fired changed0 st2 steps2 fired2 h
    have hz : applyRoundGo maxSteps [] st steps fired changed0 =
        (st, steps, fired, changed0, false) := by rfl
    rw [hz] at h
    have := congrArg (fun t => t.2.2.2.1) h
    simp at this
    exact Or.inl this
  | cons r rest ih =>
    intro st steps fired changed0 st2 steps2 fired2 h
    have hres : applyRoundGo maxSteps (r :: rest) st steps fired changed0 =
        if steps ≥ maxSteps then
          (st, steps, fired, changed0, true)
        else
          (let (stx, ch) := applyRule st r
           applyRoundGo maxSteps rest stx (steps + 1)
             (if ch then fired + 1 else fired) (changed0 ∨ ch)) := by rfl
    rw [hres] at h
    split at h
    · have := congrArg (fun t => t.2.2.2.2) h
      simp at this
    · dsimp only at h
      cases hc : (applyRule st r).2 with
      | true =>
        right
        exact applyRoundGo_steps_ge maxSteps rest (applyRule st r).1 (steps + 1)
          (if (applyRule st r).2 then fired + 1 else fired)
          (changed0 ∨ (applyRule st r).2) st2 steps2 fired2 true false h
      | false =>
        have hrec := ih (applyRule st r).1 (steps + 1)
          (if (applyRule st r).2 then fired + 1 else fired)
          (changed0 ∨ (applyRule st r).2) st2 steps2 fired2 h
        cases hrec with
        | inl hleft =>
          have hcd : (changed0 ∨ (applyRule st r).2 : Bool) = changed0 := by
            rw [hc]
            cases changed0 <;> rfl
          rw [hcd] at hleft
          exact Or.inl hleft
        | inr hgrow =>
          exact Or.inr (by omega)

/-- **A round that reports `changed = true` touched at least one rule.** -/
theorem applyRound_changed_touches (maxSteps : Nat) {st : FactState} {rules : Program}
    {steps fired : Nat} {st2 : FactState} {steps2 fired2 : Nat}
    (h : applyRound maxSteps st rules steps fired = (st2, steps2, fired2, true, false)) :
    steps2 ≥ steps + 1 := by
  have hgo := applyRoundGo_changed_touches maxSteps rules st steps fired false
    st2 steps2 fired2 h
  cases hgo with
  | inl hc => cases hc
  | inr hgrow => exact hgrow

/-! ## A round that changed nothing is a fixpoint -/

/-- **Round-level fixpoint.** A round fold that reports no bound hit and
no change is a genuine fixpoint of the rule application: the state is
returned verbatim, and EVERY rule of the program returns `(state, false)`
when applied to it. Induction on the rule list, generalising the incoming
state and changed flag; the `true` branch is impossible because the
changed flag never resets (monotonicity), and the `false` branch is the
`applyRule` no-change contract applied rule by rule. -/
theorem applyRoundGo_no_change (maxSteps : Nat) :
    ∀ (rs : Program) (st : FactState) (steps fired : Nat) (changed0 : Bool)
      (st2 : FactState) (steps2 fired2 : Nat),
      applyRoundGo maxSteps rs st steps fired changed0 = (st2, steps2, fired2, false, false) →
      st2 = st ∧ ∀ r ∈ rs, applyRule st r = (st, false) := by
  intro rs
  induction rs with
  | nil =>
    intro st steps fired changed0 st2 steps2 fired2 h
    have hz : applyRoundGo maxSteps [] st steps fired changed0 =
        (st, steps, fired, changed0, false) := by rfl
    rw [hz] at h
    refine ⟨(congrArg (fun t => t.1) h).symm, ?_⟩
    intro r hr
    cases hr
  | cons r rest ih =>
    intro st steps fired changed0 st2 steps2 fired2 h
    have hres : applyRoundGo maxSteps (r :: rest) st steps fired changed0 =
        if steps ≥ maxSteps then
          (st, steps, fired, changed0, true)
        else
          (let (stx, ch) := applyRule st r
           applyRoundGo maxSteps rest stx (steps + 1)
             (if ch then fired + 1 else fired) (changed0 ∨ ch)) := by rfl
    rw [hres] at h
    split at h
    · have := congrArg (fun t => t.2.2.2.2) h
      simp at this
    · dsimp only at h
      cases hc : (applyRule st r).2 with
      | true =>
        have hchained : (changed0 ∨ (applyRule st r).2 : Bool) = true := by
          rw [hc]
          cases changed0 <;> rfl
        have hmono := applyRoundGo_changed_mono maxSteps rest (applyRule st r).1 (steps + 1)
          (if (applyRule st r).2 then fired + 1 else fired)
          (changed0 ∨ (applyRule st r).2) st2 steps2 fired2 false false h hchained
        cases hmono
      | false =>
        have har : applyRule st r = (st, false) := by
          have h1 : (applyRule st r).1 = st := applyRule_false_state st r hc
          have heta : applyRule st r = ((applyRule st r).1, (applyRule st r).2) := rfl
          rw [heta, h1, hc]
        have hrec := ih (applyRule st r).1 (steps + 1)
          (if (applyRule st r).2 then fired + 1 else fired)
          (changed0 ∨ (applyRule st r).2) st2 steps2 fired2 h
        rw [har] at hrec
        refine ⟨hrec.1, ?_⟩
        intro s hs
        simp only [List.mem_cons] at hs
        cases hs with
        | inl hseq => rw [hseq]; exact har
        | inr hmem => exact hrec.2 s hmem

/-- **Round-level fixpoint, stated for `applyRound`.** If a round reports
no change (and the bound did not stop it), the round's state is the state
it started with, and every rule applied to it reports no change. -/
theorem round_no_change_is_fixpoint (maxSteps : Nat) (st : FactState) (rules : Program)
    (steps fired : Nat)
    (h : applyRound maxSteps st rules steps fired =
      ((applyRound maxSteps st rules steps fired).1,
       (applyRound maxSteps st rules steps fired).2.1,
       (applyRound maxSteps st rules steps fired).2.2.1, false, false)) :
    ∀ r ∈ rules,
      applyRule (applyRound maxSteps st rules steps fired).1 r =
        ((applyRound maxSteps st rules steps fired).1, false) := by
  have hnc := applyRoundGo_no_change maxSteps rules st steps fired false
    (applyRound maxSteps st rules steps fired).1
    (applyRound maxSteps st rules steps fired).2.1
    (applyRound maxSteps st rules steps fired).2.2.1 h
  intro r hr
  have := hnc.2 r hr
  rw [hnc.1]
  exact this

/-! ## The bounded run: safety bound, bound honesty, fixpoint correctness -/

/-- **Safety bound, run level.** `runGo` starts at `steps = 0 ≤ maxSteps`
and every round preserves `steps ≤ maxSteps` (the engine checks the bound
before every touch), so a bounded run never exceeds its budget. -/
theorem runGo_steps_le (maxSteps : Nat) :
    ∀ (fuel : Nat) (st : FactState) (steps fired : Nat) (rules : Program),
      steps ≤ maxSteps →
      (runGo maxSteps fuel st steps fired rules).steps ≤ maxSteps := by
  intro fuel
  induction fuel with
  | zero =>
    intro st steps fired rules hle
    have hz : (runGo maxSteps 0 st steps fired rules).steps = steps := by
      simp [runGo]
      by_cases hr : rules = [] <;> simp [hr]
    rw [hz]
    exact hle
  | succ fuel' ih =>
    intro st steps fired rules hle
    cases hround : applyRound maxSteps st rules steps fired with
    | mk st2 p =>
      cases p with
      | mk steps2 q =>
        cases q with
        | mk fired2 r3 =>
          cases r3 with
          | mk changed hit =>
            have hrfl : applyRoundGo maxSteps rules st steps fired false =
                applyRound maxSteps st rules steps fired := rfl
            cases hit with
            | true =>
              have hz : (runGo maxSteps (fuel' + 1) st steps fired rules).steps = steps2 := by
                simp [runGo, hround]
              rw [hz]
              exact applyRoundGo_steps_le maxSteps rules st steps fired false st2 steps2 fired2
                changed true hle (by rw [hrfl, hround])
            | false =>
              cases changed with
              | true =>
                have hz : (runGo maxSteps (fuel' + 1) st steps fired rules).steps =
                    (runGo maxSteps fuel' st2 steps2 fired2 rules).steps := by
                  simp [runGo, hround]
                rw [hz]
                exact ih st2 steps2 fired2 rules
                  (applyRoundGo_steps_le maxSteps rules st steps fired false st2 steps2 fired2
                    true false hle (by rw [hrfl, hround]))
              | false =>
                have hz : (runGo maxSteps (fuel' + 1) st steps fired rules).steps = steps2 := by
                  simp [runGo, hround]
                rw [hz]
                exact applyRoundGo_steps_le maxSteps rules st steps fired false st2 steps2 fired2
                  false false hle (by rw [hrfl, hround])

/-- **R757.5 (safety bound).** A bounded run never exceeds its step budget. -/
theorem runBounded_steps_le (base : List GFact) (rules : Program) (maxSteps : Nat) :
    (runBounded base rules maxSteps).steps ≤ maxSteps :=
  runGo_steps_le maxSteps maxSteps (seedState base) 0 0 rules (Nat.zero_le maxSteps)

/-- **Bound honesty.** If a bounded run reports `complete = false`, it
really hit the step budget: the invariant `steps + fuel ≥ maxSteps` is
maintained by every round (a changed round touched at least one rule, so
its steps grew by at least one while the fuel dropped by one), and at
`fuel = 0` the invariant IS the budget hit. The engine never reports an
unreached fixpoint as incomplete. -/
theorem runGo_incomplete_steps (maxSteps : Nat) :
    ∀ (fuel : Nat) (st : FactState) (steps fired : Nat) (rules : Program),
      steps + fuel ≥ maxSteps →
      (runGo maxSteps fuel st steps fired rules).complete = false →
      (runGo maxSteps fuel st steps fired rules).steps ≥ maxSteps := by
  intro fuel
  induction fuel with
  | zero =>
    intro st steps fired rules hinv hcomp
    by_cases hr : rules = []
    · have hz : (runGo maxSteps 0 st steps fired rules).complete = true := by
        simp [runGo, hr]
      rw [hz] at hcomp
      cases hcomp
    · have hz : (runGo maxSteps 0 st steps fired rules).steps = steps := by
        simp [runGo, hr]
      rw [hz]
      omega
  | succ fuel' ih =>
    intro st steps fired rules hinv hcomp
    cases hround : applyRound maxSteps st rules steps fired with
    | mk st2 p =>
      cases p with
      | mk steps2 q =>
        cases q with
        | mk fired2 r3 =>
          cases r3 with
          | mk changed hit =>
            cases hit with
            | true =>
              have hz : (runGo maxSteps (fuel' + 1) st steps fired rules).steps = steps2 := by
                simp [runGo, hround]
              rw [hz]
              exact applyRoundGo_hit_bound maxSteps rules st steps fired false st2 steps2 fired2
                changed
                  (by rw [show applyRoundGo maxSteps rules st steps fired false =
                    applyRound maxSteps st rules steps fired from rfl, hround])
            | false =>
              cases changed with
              | true =>
                have hz : (runGo maxSteps (fuel' + 1) st steps fired rules).steps =
                    (runGo maxSteps fuel' st2 steps2 fired2 rules).steps := by
                  simp [runGo, hround]
                have hcomp' : (runGo maxSteps fuel' st2 steps2 fired2 rules).complete = false := by
                  simp [runGo, hround] at hcomp
                  exact hcomp
                have htouch : steps2 ≥ steps + 1 :=
                  applyRound_changed_touches maxSteps hround
                rw [hz]
                exact ih st2 steps2 fired2 rules (by omega) hcomp'
              | false =>
                have hcomp' : (runGo maxSteps (fuel' + 1) st steps fired rules).complete = true := by
                  simp [runGo, hround]
                rw [hcomp'] at hcomp
                cases hcomp

/-- **R757.5 (bound honesty).** A bounded run that reports
`complete = false` has consumed its whole step budget. -/
theorem runBounded_incomplete_hits_bound (base : List GFact) (rules : Program)
    (maxSteps : Nat)
    (h : (runBounded base rules maxSteps).complete = false) :
    (runBounded base rules maxSteps).steps ≥ maxSteps :=
  runGo_incomplete_steps maxSteps maxSteps (seedState base) 0 0 rules
    (by omega) h

/-- The fact-bearing state of a finished run. -/
def resultState (res : RunResult) : FactState := ⟨res.facts, res.derived⟩

/-- **Fixpoint correctness, run level.** When a bounded run reports
`complete = true`, its final state is a genuine fixpoint of the rule
application: no rule can add anything. Induction on the round counter:
the `fuel = 0` exit has an empty program (vacuous), a changed round
recurses, and a completed round with no change is the round-level
fixpoint lemma. -/
theorem runGo_complete_is_fixpoint (maxSteps : Nat) :
    ∀ (fuel : Nat) (st : FactState) (steps fired : Nat) (rules : Program),
      (runGo maxSteps fuel st steps fired rules).complete = true →
      ∀ r ∈ rules,
        applyRule (resultState (runGo maxSteps fuel st steps fired rules)) r =
          (resultState (runGo maxSteps fuel st steps fired rules), false) := by
  intro fuel
  induction fuel with
  | zero =>
    intro st steps fired rules hcomp
    by_cases hr : rules = []
    · rw [hr]
      intro r hr'
      cases hr'
    · have hz : (runGo maxSteps 0 st steps fired rules).complete = false := by
        simp [runGo, hr]
      rw [hz] at hcomp
      cases hcomp
  | succ fuel' ih =>
    intro st steps fired rules hcomp
    cases hround : applyRound maxSteps st rules steps fired with
    | mk st2 p =>
      cases p with
      | mk steps2 q =>
        cases q with
        | mk fired2 r3 =>
          cases r3 with
          | mk changed hit =>
            cases hit with
            | true =>
              have hz : (runGo maxSteps (fuel' + 1) st steps fired rules).complete = false := by
                simp [runGo, hround]
              rw [hz] at hcomp
              cases hcomp
            | false =>
              cases changed with
              | true =>
                have hgo : (runGo maxSteps (fuel' + 1) st steps fired rules) =
                    runGo maxSteps fuel' st2 steps2 fired2 rules := by
                  simp [runGo, hround]
                rw [hgo] at hcomp ⊢
                intro r hr
                exact ih st2 steps2 fired2 rules hcomp r hr
              | false =>
                have hres : resultState (runGo maxSteps (fuel' + 1) st steps fired rules) = st2 := by
                  simp [resultState, runGo, hround]
                rw [hres]
                have hround' : applyRound maxSteps st rules steps fired =
                    (st2, steps2, fired2, false, false) := hround
                cases applyRoundGo_no_change maxSteps rules st steps fired false
                    st2 steps2 fired2 hround' with
                | intro h1 h2 =>
                  subst h1
                  intro r hr
                  exact h2 r hr

/-- **R757.5 (fixpoint correctness).** A bounded run that reports
`complete = true` is a genuine fixpoint: no rule of the program can add
anything to its final state. -/
theorem runBounded_complete_is_fixpoint (base : List GFact) (rules : Program)
    (maxSteps : Nat)
    (h : (runBounded base rules maxSteps).complete = true) :
    ∀ r ∈ rules,
      applyRule (resultState (runBounded base rules maxSteps)) r =
        (resultState (runBounded base rules maxSteps), false) :=
  runGo_complete_is_fixpoint maxSteps maxSteps (seedState base) 0 0 rules h

/-! ## Totality -/

/-- **Termination, stated honestly.** `runGo` is defined by structural
recursion on the round counter `fuel`: every call either returns or makes
one recursive call on a strictly smaller fuel, so the model's fixpoint
computation always terminates — there is no partiality to eliminate. (In
a total functional model this existential is trivially inhabited; the
operational content of termination is the trio above: the budget is never
exceeded, an incomplete report always means the budget was hit, and a
complete report is a genuine fixpoint.) -/
theorem runGo_terminates (maxSteps fuel : Nat) (st : FactState) (steps fired : Nat)
    (rules : Program) :
    ∃ res : RunResult, runGo maxSteps fuel st steps fired rules = res :=
  ⟨runGo maxSteps fuel st steps fired rules, rfl⟩

/-- **R757.5 — the fixpoint computation terminates, bounded, and honest.**
The bounded run never exceeds its step budget; an incomplete report always
means the budget was hit; a complete report is a genuine fixpoint. -/
theorem fixpoint_run_is_bounded_and_honest (base : List GFact) (rules : Program)
    (maxSteps : Nat) :
    (runBounded base rules maxSteps).steps ≤ maxSteps ∧
      ((runBounded base rules maxSteps).complete = false →
        (runBounded base rules maxSteps).steps ≥ maxSteps) ∧
      ((runBounded base rules maxSteps).complete = true →
        ∀ r ∈ rules,
          applyRule (resultState (runBounded base rules maxSteps)) r =
            (resultState (runBounded base rules maxSteps), false)) :=
  ⟨runBounded_steps_le base rules maxSteps,
    fun h => runBounded_incomplete_hits_bound base rules maxSteps h,
    fun h => runBounded_complete_is_fixpoint base rules maxSteps h⟩

end ReasonerModel
