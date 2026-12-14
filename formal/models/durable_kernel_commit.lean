/-!
# Cross-shard atomic commit — MEDULLA-DURABLE-KERNEL-R881.6

**Spec row.** `MEDULLA-DURABLE-KERNEL-R881.6`: "A cross-shard transaction
commits on every shard or on none. … a cross-shard transaction either commits
on every participating shard or commits on none; no shard is left holding a
half-commit." Formal: `dk/cross_shard_atomic_commit`. Refuses:
`FORMAL_CHECK_FAILED`.

**What the kernel implements.** `crates/medulla-raft-xshard/src/cross_shard_txn/mod.rs`
(`CrossShardCoordinator::commit_cross_shard_inner`) and
`crates/medulla-raft-xshard/src/cross_shard_txn/commit.rs` (`run_prepare_phase`,
`prepare_participant`, `apply_commit`, `apply_abort`, `recover_in_doubt`):

* Phase 1 prepares every writing participant. A participant that passes its
  group-presence, placement-fence and OCC read-set checks persists its durable
  prepare record *before* voting YES (commit-before-vote); a participant that
  fails any check votes NO and persists nothing.
* The atomic commit point records one durable decision: COMMIT iff every
  writing participant voted YES (`all_yes && prepared_groups.len() ==
  writing.len()`), else ABORT.
* Phase 2 applies the decision: COMMIT applies every prepared slice through
  each group's replicated write path and then clears the prepare records;
  ABORT clears every prepared record and applies nothing (a true rollback).
* Recovery reads the durable decision record as the sole oracle: a COMMIT
  record re-runs phase 2 commit; an in-doubt transaction with prepares but no
  decision is presumed abort — the decision is recorded ABORT and the prepares
  cleared.

**Model.** A fixed three-participant universe (the writing participants; two
graphs can share a group, so a participant is a shard the decision covers). The
environment — which participants can prepare (group running, placement fence
current, OCC read-set valid) — is an oracle fixed at protocol start. The state
carries the durable prepare records, the durable decision record, and the
phase-2 applied flags. The step relation has four rules: `xprepare` (a phase-1
vote with its durable record), `xdecide` (the atomic commit point), `xapply`
(phase 2 under either decision), `xrecover` (presumed-abort recovery of an
in-doubt transaction). The inductive invariant over `XStepStar` from the
initial state proves the atomicity theorem: the applied flags are all true or
all false, and nothing is ever applied without the COMMIT record.

**Recorded deviations** (the kernel is the spec; the model is its abstraction):

* The universe is exactly the writing participants. A read-only participant
  (empty write-set) skips the durable protocol entirely (the read-only fast
  path of `split_participants`): it writes no durable record and is never
  applied in phase 2, so it cannot affect the atomicity of the durable
  protocol.
* The environment is fixed at protocol start. In the kernel each prepare
  validates against live state; a validation that fails mid-protocol only
  turns a YES into a NO, and a NO is always safe (the decision becomes ABORT),
  so fixing the oracle cannot turn an atomicity violation into a legal state.
* Infrastructure failures (a redb error, a group vanishing mid-phase-2) are
  collapsed into the NO/ABORT shape: the caller treats the transaction as
  aborted, and no COMMIT record can exist without a full YES round. The
  model's rules never produce a COMMIT without every participant having
  prepared.
* The recoverable variant's decision certificate and parent-receipt retention
  are orthogonal to atomicity: both paths write the same single durable
  decision record, which is the model's `decision`.
* Prepare-record garbage collection is folded into the phase-2 rules
  (`xapply` clears the records it disposes of), mirroring `apply_commit` /
  `apply_abort` clearing each record after applying or rolling it back.
* Core-only Lean 4 (pinned `leanprover/lean4:v4.37.0-rc2`, no Mathlib): only
  `omega`, case analysis, or `decide` over finite data. No `sorry`, no
  `admit`, no `native_decide`, no `axiom`.
-/

namespace Medulla.DurableKernel.Commit

/-! ## The participant universe -/

/-- The model's participants: three writing shards. -/
inductive Participant where
  | p0
  | p1
  | p2
  deriving DecidableEq

/-- The participant list the protocol's tallies run over. -/
def participants : List Participant :=
  [Participant.p0, Participant.p1, Participant.p2]

/-! ## The protocol state -/

/-- The cross-shard transaction state. `env` is the per-participant verdict
(the group is running, its placement fence is current, and its OCC read-set is
still valid); `prep` says whether the durable prepare record exists
(commit-before-vote); `decision` is the durable decision record (none = the
prepare phase, `some true` = COMMIT, `some false` = ABORT); `applied` says
whether phase 2 applied the transaction on the participant's shard. -/
structure XState where
  env : Participant → Bool
  prep : Participant → Bool
  decision : Option Bool
  applied : Participant → Bool

/-- The initial state for an environment: no records, no decision, nothing
applied. -/
def xinitial (env : Participant → Bool) : XState :=
  { env := env,
    prep := fun _ => false,
    decision := none,
    applied := fun _ => false }

/-- Every verdict is YES: the COMMIT condition of the atomic commit point. -/
def allYesB (s : XState) : Bool :=
  participants.all (fun p => s.env p)

/-- The prepare phase has fully resolved: every participant's durable record
exists exactly when its verdict is YES. -/
def resolvedB (s : XState) : Bool :=
  participants.all (fun p => s.prep p == s.env p)

/-- At least one durable prepare record exists: the in-doubt condition of the
presumed-abort recovery. -/
def anyPrepB (s : XState) : Bool :=
  participants.any (fun p => s.prep p)

/-! ## The protocol rules -/

/-- Phase 1, one participant: the prepare vote. A state past the decision
point no longer prepares. Otherwise the verdict persists the durable record
(commit-before-vote): a YES vote writes the record, a NO vote writes nothing. -/
def xprepare (s : XState) (p : Participant) : Option XState :=
  if s.decision.isSome then none
  else some { s with prep := fun q => if q = p then s.env p else s.prep q }

/-- The atomic commit point: the decision is recorded exactly once, after the
prepare phase has fully resolved. COMMIT iff every verdict was YES. -/
def xdecide (s : XState) : Option XState :=
  if s.decision.isSome then none
  else if !resolvedB s then none
  else some { s with decision := some (allYesB s) }

/-- Phase 2: apply the recorded decision. COMMIT applies the transaction on
every writing participant and clears the prepare records; ABORT clears every
prepare record and applies nothing. Both are idempotent — a recovery retry
re-runs them against the same record. -/
def xapply (s : XState) : Option XState :=
  if s.decision.isSome then
    if s.decision = some true then
      some { s with applied := fun _ => true, prep := fun _ => false }
    else
      some { s with prep := fun _ => false }
  else
    none

/-- Recovery of an in-doubt transaction: prepares exist but no decision does.
The kernel presumes abort — the decision record is written ABORT and the
prepares are cleared. A recorded decision (either way) is not re-decided:
recovery reads the record as the sole oracle. -/
def xrecover (s : XState) : Option XState :=
  if s.decision.isSome then none
  else if !anyPrepB s then none
  else some { s with decision := some false, prep := fun _ => false }

/-! ## The step relation -/

/-- The model's step relation: the inductive closure of the rules. -/
inductive XStep : XState → XState → Prop where
  | prepare (s : XState) (p : Participant) (t : XState)
      (h : xprepare s p = some t) : XStep s t
  | decide (s : XState) (t : XState)
      (h : xdecide s = some t) : XStep s t
  | apply (s : XState) (t : XState)
      (h : xapply s = some t) : XStep s t
  | recover (s : XState) (t : XState)
      (h : xrecover s = some t) : XStep s t

/-- Reflexive-transitive closure: the reachable-state relation. -/
inductive XStepStar : XState → XState → Prop
  | refl (c : XState) : XStepStar c c
  | tail {c d e : XState} : XStep c d → XStepStar d e → XStepStar c e

/-- A state is reachable when the protocol can get there from the initial
state for the environment. -/
def XReachable (env : Participant → Bool) (s : XState) : Prop :=
  XStepStar (xinitial env) s

theorem xstepStar_induction {P : XState → Prop}
    (hStep : ∀ {c d : XState}, XStep c d → P c → P d) :
    ∀ {c e : XState}, XStepStar c e → P c → P e := by
  intro c e h
  induction h with
  | refl _ => exact id
  | tail hst hrest ih => exact fun hp => ih (hStep hst hp)

/-! ## The inductive invariant -/

/-- The inductive invariant. Three components: nothing is applied without the
COMMIT record; the applied flags are all true or all false (the all-or-none
property — no shard is ever left holding a half-commit); and a durable prepare
record exists only where the verdict was YES. -/
structure XInv (s : XState) : Prop where
  appliedImpliesCommit : ∀ p, s.applied p = true → s.decision = some true
  allOrNone : (∀ p, s.applied p = true) ∨ (∀ p, s.applied p = false)
  prepImpliesEnv : ∀ p, s.prep p = true → s.env p = true

/-- The initial state satisfies the invariant: nothing is applied and no
prepare record exists, so the first and third components hold vacuously and
the second holds on its false side. -/
theorem xinv_initial (env : Participant → Bool) : XInv (xinitial env) := by
  refine ⟨?_, ?_, ?_⟩
  · intro p hp
    dsimp only [xinitial] at hp
    cases hp
  · exact Or.inr (fun p => rfl)
  · intro p hp
    dsimp only [xinitial] at hp
    cases hp

/-- A phase-1 vote preserves the invariant: only the preparing participant's
record moves, and a record is written only from a YES verdict. -/
theorem xinv_prepare {c c' : XState} (p : Participant) (hi : XInv c)
    (h : xprepare c p = some c') : XInv c' := by
  dsimp only [xprepare] at h
  by_cases hG : c.decision.isSome = true
  · rw [ite_eq_left hG] at h
    cases h
  · rw [ite_eq_right hG] at h
    have hrec := Option.some.inj h
    have hApp : c'.applied = c.applied := by rw [← hrec]
    have hDec : c'.decision = c.decision := by rw [← hrec]
    have hEnv : c'.env = c.env := by rw [← hrec]
    refine ⟨?_, ?_, ?_⟩
    · intro q hq
      rw [hApp] at hq
      rw [hDec]
      exact hi.appliedImpliesCommit q hq
    · cases hi.allOrNone with
      | inl hAll => exact Or.inl (fun q => by rw [hApp]; exact hAll q)
      | inr hNone => exact Or.inr (fun q => by rw [hApp]; exact hNone q)
    · intro q hq
      have hPrep : c'.prep q =
          if q = p then c.env p else c.prep q := by
        rw [← hrec]
      rw [hPrep] at hq
      by_cases hqp : q = p
      · rw [ite_eq_left hqp] at hq
        rw [hEnv, hqp]
        exact hq
      · rw [ite_eq_right hqp] at hq
        rw [hEnv]
        exact hi.prepImpliesEnv q hq

/-- The atomic commit point preserves the invariant: it records the decision
and moves nothing else, so the applied flags, the records, and the verdicts
are untouched. (In the prepare phase nothing is applied, so the first
component's hypothesis is vacuous there.) -/
theorem xinv_decide {c c' : XState} (hi : XInv c) (h : xdecide c = some c') : XInv c' := by
  dsimp only [xdecide] at h
  by_cases hG1 : c.decision.isSome = true
  · rw [ite_eq_left hG1] at h
    cases h
  · rw [ite_eq_right hG1] at h
    by_cases hG2 : (!resolvedB c) = true
    · rw [ite_eq_left hG2] at h
      cases h
    · rw [ite_eq_right hG2] at h
      have hrec := Option.some.inj h
      have hApp : c'.applied = c.applied := by rw [← hrec]
      have hPrep : c'.prep = c.prep := by rw [← hrec]
      refine ⟨?_, ?_, ?_⟩
      · intro q hq
        rw [hApp] at hq
        have hcon := hi.appliedImpliesCommit q hq
        have hnone : c.decision = none := by
          generalize hd : c.decision = d
          cases d with
          | none => rfl
          | some b =>
            rw [hd] at hG1
            exact absurd rfl hG1
        rw [hnone] at hcon
        cases hcon
      · cases hi.allOrNone with
        | inl hAll => exact Or.inl (fun q => by rw [hApp]; exact hAll q)
        | inr hNone => exact Or.inr (fun q => by rw [hApp]; exact hNone q)
      · intro q hq
        rw [hPrep] at hq
        have hEnv : c'.env = c.env := by rw [← hrec]
        rw [hEnv]
        exact hi.prepImpliesEnv q hq

/-- Phase 2 preserves the invariant. Under COMMIT every shard applies (the
first disjunct of all-or-none) and the COMMIT record stands; under ABORT
nothing applies, the records are cleared, and the applied flags are untouched
— the second disjunct carries. -/
theorem xinv_apply {c c' : XState} (hi : XInv c) (h : xapply c = some c') : XInv c' := by
  dsimp only [xapply] at h
  by_cases hG : c.decision.isSome = true
  · rw [ite_eq_left hG] at h
    by_cases hD : c.decision = some true
    · rw [ite_eq_left hD] at h
      have hrec := Option.some.inj h
      have hApp : c'.applied = fun _ => true := by rw [← hrec]
      have hDec : c'.decision = c.decision := by rw [← hrec]
      refine ⟨?_, ?_, ?_⟩
      · intro q hq
        rw [hDec, hD]
      · exact Or.inl (fun q => by rw [hApp])
      · intro q hq
        have hPrep : c'.prep = fun _ => false := by rw [← hrec]
        rw [hPrep] at hq
        cases hq
    · rw [ite_eq_right hD] at h
      have hrec := Option.some.inj h
      have hApp : c'.applied = c.applied := by rw [← hrec]
      have hDec : c'.decision = c.decision := by rw [← hrec]
      refine ⟨?_, ?_, ?_⟩
      · intro q hq
        rw [hApp] at hq
        rw [hDec]
        exact hi.appliedImpliesCommit q hq
      · cases hi.allOrNone with
        | inl hAll => exact Or.inl (fun q => by rw [hApp]; exact hAll q)
        | inr hNone => exact Or.inr (fun q => by rw [hApp]; exact hNone q)
      · intro q hq
        have hPrep : c'.prep = fun _ => false := by rw [← hrec]
        rw [hPrep] at hq
        cases hq
  · rw [ite_eq_right hG] at h
    cases h

/-- Presumed-abort recovery preserves the invariant: it records ABORT and
clears the prepares; the applied flags and the verdicts are untouched. (In a
state with no decision nothing is applied — the first component's hypothesis
is vacuous there.) -/
theorem xinv_recover {c c' : XState} (hi : XInv c) (h : xrecover c = some c') : XInv c' := by
  dsimp only [xrecover] at h
  by_cases hG1 : c.decision.isSome = true
  · rw [ite_eq_left hG1] at h
    cases h
  · rw [ite_eq_right hG1] at h
    by_cases hG2 : (!anyPrepB c) = true
    · rw [ite_eq_left hG2] at h
      cases h
    · rw [ite_eq_right hG2] at h
      have hrec := Option.some.inj h
      have hApp : c'.applied = c.applied := by rw [← hrec]
      refine ⟨?_, ?_, ?_⟩
      · intro q hq
        rw [hApp] at hq
        have hcon := hi.appliedImpliesCommit q hq
        have hnone : c.decision = none := by
          generalize hd : c.decision = d
          cases d with
          | none => rfl
          | some b =>
            rw [hd] at hG1
            exact absurd rfl hG1
        rw [hnone] at hcon
        cases hcon
      · cases hi.allOrNone with
        | inl hAll => exact Or.inl (fun q => by rw [hApp]; exact hAll q)
        | inr hNone => exact Or.inr (fun q => by rw [hApp]; exact hNone q)
      · intro q hq
        have hPrep : c'.prep = fun _ => false := by rw [← hrec]
        rw [hPrep] at hq
        cases hq

/-- **The invariant is preserved by every step.** -/
theorem xinv_preserved {s t : XState} (h : XStep s t) (hi : XInv s) : XInv t := by
  cases h with
  | prepare p t hz => exact xinv_prepare p hi hz
  | decide t hz => exact xinv_decide hi hz
  | apply t hz => exact xinv_apply hi hz
  | recover t hz => exact xinv_recover hi hz

/-- **Reachability implies the invariant.** Every state the protocol can reach
from the initial state satisfies `XInv`. -/
theorem xinv_reachable (env : Participant → Bool) {c : XState}
    (hc : XStepStar (xinitial env) c) : XInv c :=
  xstepStar_induction xinv_preserved hc (xinv_initial env)

/-! ## The atomicity theorems (spec row MEDULLA-DURABLE-KERNEL-R881.6) -/

/-- **R881.6 — Cross-shard atomic commit.** A cross-shard transaction commits
on every shard or on none: along every protocol run the applied flags are all
true or all false — no shard is ever left holding a half-commit. -/
theorem dk_cross_shard_atomic_commit (env : Participant → Bool) (c : XState)
    (hc : XReachable env c) :
    (∀ p : Participant, c.applied p = true) ∨
      (∀ p : Participant, c.applied p = false) :=
  (xinv_reachable env hc).allOrNone

/-- **No half-commit.** If any shard holds applied state, every shard does:
the phase-2 apply is all-or-nothing by the invariant. -/
theorem dk_no_half_commit (env : Participant → Bool) (c : XState)
    (hc : XReachable env c) (hex : ∃ p, c.applied p = true) :
    ∀ q, c.applied q = true := by
  obtain ⟨p, hp⟩ := hex
  cases (xinv_reachable env hc).allOrNone with
  | inl h => exact h
  | inr hNone =>
    have hfalse : c.applied p = false := hNone p
    rw [hp] at hfalse
    cases hfalse

/-- **Nothing applies without the COMMIT record.** Applied state exists only
under a recorded COMMIT decision. -/
theorem dk_committed_requires_commit_record (env : Participant → Bool)
    (c : XState) (hc : XReachable env c) (hex : ∃ p, c.applied p = true) :
    c.decision = some true :=
  (xinv_reachable env hc).appliedImpliesCommit hex.choose hex.choose_spec

/-- **An abort applies nothing.** Under a recorded ABORT decision no shard
holds applied state: the rollback is total. -/
theorem dk_abort_applies_nothing (env : Participant → Bool) (c : XState)
    (hc : XReachable env c) (hD : c.decision = some false) :
    ∀ p, c.applied p = false := by
  cases (xinv_reachable env hc).allOrNone with
  | inl hAll =>
    have h1 : c.decision = some true :=
      (xinv_reachable env hc).appliedImpliesCommit Participant.p0
        (hAll Participant.p0)
    rw [hD] at h1
    have htf := Option.some.inj h1
    cases htf
  | inr h => exact h

/-- **A prepare record is a YES vote.** Every durable prepare record was
written from a YES verdict (commit-before-vote). -/
theorem dk_prepare_is_yes (env : Participant → Bool) (c : XState)
    (hc : XReachable env c) (p : Participant) (hp : c.prep p = true) :
    c.env p = true :=
  (xinv_reachable env hc).prepImpliesEnv p hp

end Medulla.DurableKernel.Commit
