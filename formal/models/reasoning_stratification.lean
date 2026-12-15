import models.reasoning_soundness

/-!
# Stratification and the unique well-founded model
(MEDULLA-FEDERATED-QUERY-R757.4)

The engine's rule language is a **negation-free** Horn language: the rule
AST (`Atom` in `reasoning_language.lean`) carries no polarity flag, and
`Rule::parse` accepts no negation syntax — a body atom is always a
positive fact atom or a `swrlb:` built-in test. Stratification exists to
tame negation (an unsafely-negated cycle has no well-founded model); with
no negation in the language, the stratification condition is structurally
satisfiable, and the real content of the row is the other half:

* every program the engine accepts **stratifies** (trivially, and only
  because the language admits no negated atom — the parser never produces
  one);
* every stratified, range-restricted program has a **unique well-founded
  (least Herbrand) model**: the consequence relation `Derives` IS that
  model (it is a model — `derives_is_model` — and it is contained in
  every model — `derives_minimal`), and any two well-founded models agree
  pointwise.

The bound test (`tests/formal/test_stratification.py`) binds the theorem
against the current model content and refuses a planted negated atom with
`FORMAL_CHECK_FAILED`: the fixture layer mirrors `Rule::parse`'s refusal,
so a program that is not in the language never reaches the theorem.
-/

namespace ReasonerModel

/-! ## Stratification -/

/-- A level assignment stratifies a program when every head atom's
predicate sits at least as high as every body atom's predicate. In a
language WITH negated body atoms this is the positive half of the
classical (Apt–Blair–Walker) stratification condition — a negative body atom
would additionally demand a strictly higher head level. The engine's rule
AST carries no polarity (module docs), so this condition is the whole of
stratification here. -/
def stratifiesWith (level : String → Nat) (program : Program) : Prop :=
  ∀ r ∈ program, ∀ h ∈ r.head, ∀ b ∈ r.body, level h.pred ≥ level b.pred

/-- A program is stratified when some level assignment stratifies it. -/
def stratifies (program : Program) : Prop :=
  ∃ level : String → Nat, stratifiesWith level program

/-- **Every program stratifies.** The proof does not even look at the
program: the constant level assignment works because the condition is
`0 ≥ 0` on a negation-free AST. This is the structural half of the row —
the engine can never accept an unstratifiable program, because its parser
can never produce a negated atom. -/
theorem every_program_stratifies (program : Program) : stratifies program :=
  ⟨fun _ => 0, by
    intro r _ h _ b _
    exact Nat.zero_le 0⟩

/-! ## The well-founded (least Herbrand) model -/

/-- `M` is a **well-founded model** of the premises and the program: it is
a model of both, and it is contained in every model — the least fixpoint
of the ground consequence operator, the unique model the stratified-
program theorem names. -/
def IsWellFoundedModel (premises : List GFact) (program : Program)
    (M : GAtom → Prop) : Prop :=
  isModel premises program M ∧
    ∀ M', isModel premises program M' → ∀ a, M a → M' a

/-- **Existence.** The consequence relation itself is the well-founded
model: `derives_is_model` makes it a model (under range restriction), and
`derives_minimal` makes it contained in every model. -/
theorem derives_is_wellFoundedModel (premises : List GFact) (program : Program)
    (hwfP : ∀ r ∈ program, rangeRestricted r) :
    IsWellFoundedModel premises program (Derives premises program) :=
  ⟨derives_is_model premises program hwfP,
    fun M' hM' a h => derives_minimal M' hM' a h⟩

/-- **Uniqueness, pointwise.** Any two well-founded models agree on every
ground atom: each is contained in the other (each is a model, each is
least). -/
theorem wellFoundedModels_unique {premises : List GFact} {program : Program}
    {M₁ M₂ : GAtom → Prop}
    (h₁ : IsWellFoundedModel premises program M₁)
    (h₂ : IsWellFoundedModel premises program M₂) :
    ∀ a, M₁ a ↔ M₂ a := by
  intro a
  constructor
  · intro h
    exact h₁.2 M₂ h₂.1 a h
  · intro h
    exact h₂.2 M₁ h₁.1 a h

/-- **R757.4 — stratified programs have unique well-founded models.**
Every program stratifies (the language is negation-free), and for a
range-restricted program the well-founded model exists (`Derives` itself)
and is unique up to pointwise agreement: every well-founded model has
exactly the same atoms as `Derives`. -/
theorem stratified_programs_have_unique_wellFounded_models
    (base : List GFact) (rules : Program)
    (hwfP : ∀ r ∈ rules, rangeRestricted r) :
    stratifies rules ∧
      IsWellFoundedModel base rules (Derives base rules) ∧
      ∀ M, IsWellFoundedModel base rules M →
        ∀ a, Derives base rules a ↔ M a := by
  refine ⟨every_program_stratifies rules,
    derives_is_wellFoundedModel base rules hwfP, ?_⟩
  intro M hM a
  constructor
  · intro hD
    exact (wellFoundedModels_unique hM
      (derives_is_wellFoundedModel base rules hwfP) a).mpr hD
  · intro hMa
    exact hM.2 (Derives base rules) (derives_is_model base rules hwfP) a hMa

end ReasonerModel
