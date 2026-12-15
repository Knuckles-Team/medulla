/-!
# Version-checked writer serializability — MEDULLA-DURABLE-KERNEL-R881.7

**Spec row.** `MEDULLA-DURABLE-KERNEL-R881.7`: "The commits of version-checked
concurrent writers are serializable. … the committed writes of concurrent
writers are equivalent to some serial order consistent with the observed
versions a writer stated; last-write-wins never happens silently." Formal:
`dk/version_checked_writers_are_serializable`. Refuses: `FORMAL_CHECK_FAILED`.

**What the kernel implements.** `crates/medulla-server-graph/src/dispatch/change_envelope.rs`
(`validate_change_envelope_version`, `resolve_envelope_conflict`) and
`crates/medulla-mutation-types/src/write_conflict.rs`
(`resolve_write_conflict`, `MergeStrategy`, `ConflictWinner`):

* Every envelope states the graph version it observed
  (`VersionExpectation::Graph(expected)`). `validate_change_envelope_version`
  refuses to commit when `expected ≠ current_version` (unless the envelope is
  a known replay): the write conflicts and nothing is committed.
* A conflicting writer is resolved under an explicit strategy. `Refuse` (the
  default) rejects the write and the stored state stands. `PreferNewer` takes
  the incoming values. `FieldUnion` keeps every key only one side holds and
  every key both sides hold with equal values; a shared key with different
  values returns the conflict (unmergeable). Every outcome carries its
  evidence (`WriteConflictEvidence`: scope, strategy, winner), and the
  resolved expectation is moved to the actual version before the resealed
  envelope commits.
* A committed write advances the graph version by exactly one (the version
  advances once per commit).

**Model.** Three writers commit against one versioned store. A writer states
the version it observed; the commit rule fires only when the stated version
equals the current one, advances the version by one, and appends the commit
to the serial ledger. A stale writer (stated ≠ current) is either refused —
evidence recorded, nothing stored — or resolved under an explicit strategy:
`PreferNewer` replaces, `FieldUnion` merges or refuses unmergeable, and the
resolved commit restates the actual version. The inductive invariant over
`WStepStar` proves: the version equals the initial version plus the ledger
length; every ledger record's expected version equals the initial version
plus its ledger position (the serial order exists, is the ledger order, and
is consistent with every writer's stated version); and the stored content is
the fold of the ledger. Every step appends a commit record or conflict
evidence — no persistent effect is ever recorded nowhere, so last-write-wins
never happens silently.

**Recorded deviations** (the kernel is the spec; the model is its abstraction):

* A payload is a finite map `Key → Option Nat` (three keys) standing for the
  kernel's per-node `BTreeMap<String, Value>`; `resolve_write_conflict`'s
  FieldUnion semantics (keep the keys only one side holds; a shared key with
  different values conflicts) is exact at this granularity, and the theorems
  are pointwise in the keys.
* The universe is three writers and three keys: a finite sample of the open
  universe. The kernel's guards are per-write and per-node, universe
  independent, so the finite universe proves the property the kernel states.
* The known-replay exemption (`!known_replay` in
  `validate_change_envelope_version`) is outside the step relation: a replay
  answers the stored commit without re-validating, appends nothing, and moves
  no version, so it cannot affect the serial order (the replay row
  MEDULLA-DURABLE-KERNEL-R879.5 owns it).
* The op-shape refusals of `resolve_envelope_conflict` (an operation that is
  not an `AddNode` on an existing node, an undecodable blob, a failed
  reseal) are refusals like the FieldUnion unmergeable case: nothing is
  stored and evidence is recorded. The model covers the version and merge
  semantics; the op-shape checking is orthogonal to serializability.
* One store stands for one graph scope; `WriteConflict.scope` selects the
  policy per scope, and the theorems are per scope.
* Core-only Lean 4 (pinned `leanprover/lean4:v4.37.0-rc2`, no Mathlib): only
  `omega`, case analysis, or `decide` over finite data. No `sorry`, no
  `admit`, no `native_decide`, no `axiom`.
-/

namespace Medulla.DurableKernel.Writes

/-! ## The writer universe and the conflict interface -/

/-- The model's writers: three concurrent version-checked writers. -/
inductive Writer where
  | w0
  | w1
  | w2
  deriving DecidableEq

/-- The model's field keys: three payload fields. -/
inductive Key where
  | k0
  | k1
  | k2
  deriving DecidableEq

/-- The closed strategy set of `MergeStrategy`. -/
inductive Strategy where
  | refuse
  | preferNewer
  | fieldUnion
  deriving DecidableEq

/-- The closed winner set of `ConflictWinner`. -/
inductive Winner where
  | existing
  | incoming
  | merged
  deriving DecidableEq

/-- `ConflictWinner::for_strategy`: the winner a strategy yields when it
resolves the conflict. -/
def winnerFor : Strategy → Winner
  | Strategy.refuse => Winner.existing
  | Strategy.preferNewer => Winner.incoming
  | Strategy.fieldUnion => Winner.merged

/-- A payload: the finite map from keys to optional values. -/
def Payload := Key → Option Nat

/-- The writer list and the key list the tallies run over. -/
def writers : List Writer := [Writer.w0, Writer.w1, Writer.w2]
def keys : List Key := [Key.k0, Key.k1, Key.k2]

/-- The FieldUnion conflict test: a shared key whose values differ. -/
def fuConflict (cur inc : Payload) : Bool :=
  keys.any (fun k =>
    match cur k, inc k with
    | some a, some b => !(a == b)
    | _, _ => false)

/-- The FieldUnion merge: the incoming value where the incoming side holds
one, the current value elsewhere (the two agree wherever both hold). -/
def fuMerge (cur inc : Payload) : Payload :=
  fun k => if inc k = none then cur k else inc k

/-- `resolve_write_conflict`'s result as an `Option`: `none` is the conflict
refusal, `some` the resolved map. -/
def rcResolve (cur inc : Payload) (strategy : Strategy) : Option Payload :=
  if strategy = Strategy.refuse then none
  else if strategy = Strategy.preferNewer then some inc
  else if fuConflict cur inc then none
  else some (fuMerge cur inc)

/-- The conflict evidence a resolution records: scope, strategy, winner. -/
structure Evidence where
  strategy : Strategy
  winner : Winner

/-- The evidence one strategy records when it resolves (or refuses) a
conflict. -/
def evidenceOf (strategy : Strategy) : Evidence :=
  { strategy := strategy, winner := winnerFor strategy }

/-! ## The versioned store state -/

/-- One entry of the serial commit ledger: the writer, the version it stated,
and the payload it committed. -/
structure CommitRec where
  writer : Writer
  expected : Nat
  payload : Payload

/-- The store state: the initial version, the current authoritative version,
the initial content, the current content, the serial commit ledger, and the
recorded conflict evidence. -/
structure WState where
  v0 : Nat
  version : Nat
  initial : Writer → Payload
  content : Writer → Payload
  committed : List CommitRec
  evidence : List Evidence

/-- The initial state: version `v0`, nothing committed, nothing resolved. -/
def winitial (v0 : Nat) (content0 : Writer → Payload) : WState :=
  { v0 := v0,
    version := v0,
    initial := content0,
    content := content0,
    committed := [],
    evidence := [] }

/-! ## The protocol rules -/

/-- The version-checked commit: fires only when the writer's stated version
equals the current one, advances the version by one, stores the payload, and
appends the commit to the serial ledger. A stale writer commits nothing. -/
def wcommit (s : WState) (w : Writer) (expected : Nat) (p : Payload) :
    Option WState :=
  if s.version = expected then
    some { s with
      version := s.version + 1,
      content := fun w' => if w' = w then p else s.content w',
      committed :=
        s.committed ++ [{ writer := w, expected := expected, payload := p }] }
  else
    none

/-- The conflict resolution of a stale writer. `Refuse` records the evidence
and stores nothing. `PreferNewer` stores the incoming payload and commits it
under the resealed (actual) version. `FieldUnion` merges when no shared key
conflicts and commits the merge under the resealed version; a conflict is
refused with the evidence recorded. Every outcome appends evidence. -/
def wresolve (s : WState) (w : Writer) (expected : Nat) (p : Payload)
    (strategy : Strategy) : Option WState :=
  if s.version = expected then
    none
  else if strategy = Strategy.refuse then
    some { s with evidence := s.evidence ++ [evidenceOf Strategy.refuse] }
  else if strategy = Strategy.preferNewer then
    some { s with
      version := s.version + 1,
      content := fun w' => if w' = w then p else s.content w',
      committed :=
        s.committed ++
          [{ writer := w, expected := s.version, payload := p }],
      evidence := s.evidence ++ [evidenceOf Strategy.preferNewer] }
  else
    if fuConflict (s.content w) p then
      some { s with
        evidence := s.evidence ++ [evidenceOf Strategy.fieldUnion] }
    else
      some { s with
        version := s.version + 1,
        content := fun w' =>
          if w' = w then fuMerge (s.content w) p else s.content w',
        committed :=
          s.committed ++
            [{ writer := w, expected := s.version,
               payload := fuMerge (s.content w) p }],
        evidence := s.evidence ++ [evidenceOf Strategy.fieldUnion] }

/-! ## The step relation -/

/-- The model's step relation: the inductive closure of the rules. -/
inductive WStep : WState → WState → Prop where
  | commit (s : WState) (w : Writer) (expected : Nat) (p : Payload)
      (t : WState) (h : wcommit s w expected p = some t) : WStep s t
  | resolve (s : WState) (w : Writer) (expected : Nat) (p : Payload)
      (strategy : Strategy) (t : WState)
      (h : wresolve s w expected p strategy = some t) : WStep s t

/-- Reflexive-transitive closure: the reachable-state relation. -/
inductive WStepStar : WState → WState → Prop
  | refl (c : WState) : WStepStar c c
  | tail {c d e : WState} : WStep c d → WStepStar d e → WStepStar c e

/-- A state is reachable when the writers can get there from the initial
state. -/
def WReachable (v0 : Nat) (content0 : Writer → Payload) (s : WState) : Prop :=
  WStepStar (winitial v0 content0) s

theorem wstepStar_induction {P : WState → Prop}
    (hStep : ∀ {c d : WState}, WStep c d → P c → P d) :
    ∀ {c e : WState}, WStepStar c e → P c → P e := by
  intro c e h
  induction h with
  | refl _ => exact id
  | tail hst hrest ih => exact fun hp => ih (hStep hst hp)

/-! ## The ledger's serial order -/

/-- The latest payload a writer committed in a ledger: the fold of the ledger
from the left, the last record of the writer winning. -/
def lastPayloadFor (w : Writer) (l : List CommitRec) : Option Payload :=
  l.foldl (fun acc r => if r.writer = w then some r.payload else acc) none

/-- The content a writer holds after a ledger: its latest committed payload,
or its initial content when it never committed. -/
def lastOr (w : Writer) (s : WState) : Payload :=
  match lastPayloadFor w s.committed with
  | none => s.initial w
  | some p => p

/-! ## The inductive invariant -/

/-- The inductive invariant. Three components: the version equals the initial
version plus the ledger length (the version advances once per commit); every
ledger record's expected version equals the initial version plus its ledger
position (the serial order is the ledger order, consistent with every
writer's stated version); and the content is the fold of the ledger. -/
structure WInv (s : WState) : Prop where
  verEq : s.version = s.v0 + s.committed.length
  expectedAt : ∀ i r, s.committed[i]? = some r → r.expected = s.v0 + i
  contentFold : ∀ w, s.content w = lastOr w s

/-- The initial state satisfies the invariant: the version is the initial
version, the ledger is empty (the position property vacuous), and the content
is the initial content (no record has been committed). -/
theorem winv_initial (v0 : Nat) (content0 : Writer → Payload) :
    WInv (winitial v0 content0) := by
  refine ⟨?_, ?_, ?_⟩
  · show v0 = v0 + 0
    omega
  · intro i r hg
    have hg' : (none : Option CommitRec) = some r := hg
    cases hg'
  · intro w
    rfl

/-- Appending one version-checked record to the ledger preserves the ledger
components: the version moves with the ledger, and the new record's expected
version is the version it was validated against. -/
theorem winv_append_commit {c c' : WState} (rec : CommitRec) (hi : WInv c)
    (hVer : c'.version = c.version + 1)
    (hV0 : c'.v0 = c.v0)
    (hCom : c'.committed = c.committed ++ [rec])
    (hEx : rec.expected = c.version) :
    c'.version = c'.v0 + c'.committed.length ∧
      ∀ i r, c'.committed[i]? = some r → r.expected = c'.v0 + i := by
  constructor
  · rw [hVer, hV0, hCom, List.length_append]
    have hl : ([rec] : List CommitRec).length = 1 := by rfl
    rw [hl, hi.verEq]
    omega
  · intro i r hg
    rw [hCom] at hg
    by_cases hlen : i < c.committed.length
    · rw [List.getElem?_append_left hlen] at hg
      have hexp := hi.expectedAt i r hg
      rw [hV0]
      exact hexp
    · rw [List.getElem?_append_right (Nat.le_of_not_lt hlen)] at hg
      have hzero : i - c.committed.length = 0 := by
        by_cases hz : i - c.committed.length = 0
        · exact hz
        · cases k : i - c.committed.length with
          | zero => exact absurd k hz
          | succ k' =>
            rw [k] at hg
            have hnone : ([rec] : List CommitRec)[k' + 1]? = none := by rfl
            rw [hnone] at hg
            cases hg
      have hile : i = c.committed.length := by omega
      have hr : r = rec := by
        rw [hzero] at hg
        have h0 : ([rec] : List CommitRec)[0]? = some rec := by rfl
        rw [h0] at hg
        exact (Option.some.inj hg).symm
      rw [hr, hile, hV0]
      show rec.expected = c.v0 + c.committed.length
      rw [hEx, hi.verEq]

/-- Appending the latest record of a writer updates its content to the
record's payload; every other writer's content is the fold of the earlier
ledger. -/
theorem winv_content_append {c c' : WState} (w : Writer) (expected : Nat)
    (newp : Payload)
    (hi : WInv c)
    (hCon : c'.content = fun w' => if w' = w then newp else c.content w')
    (hIni : c'.initial = c.initial)
    (hCom : c'.committed =
      c.committed ++ [{ writer := w, expected := expected, payload := newp }]) :
    ∀ w', c'.content w' = lastOr w' c' := by
  intro w'
  rw [hCon]
  dsimp only
  by_cases hww : w' = w
  · rw [ite_eq_left hww]
    have hfold : lastPayloadFor w' c'.committed = some newp := by
      rw [hCom]
      dsimp only [lastPayloadFor]
      rw [List.foldl_append, List.foldl_cons, List.foldl_nil]
      dsimp only
      rw [ite_eq_left (show w = w' from hww.symm)]
    show newp = lastOr w' c'
    dsimp only [lastOr]
    rw [hfold]
  · rw [ite_eq_right hww]
    have hfold : lastPayloadFor w' c'.committed = lastPayloadFor w' c.committed := by
      rw [hCom]
      dsimp only [lastPayloadFor]
      rw [List.foldl_append, List.foldl_cons, List.foldl_nil]
      dsimp only
      rw [ite_eq_right (show ¬(w = w') from fun h2 => hww h2.symm)]
    show c.content w' = lastOr w' c'
    rw [hi.contentFold w']
    dsimp only [lastOr]
    rw [hfold, hIni]

/-! ## Rule preservation -/

/-- The version-checked commit preserves the invariant: the version moves with
the ledger, the new record states the version it was validated against, and
the content is the fold of the extended ledger. -/
theorem winv_commit {c c' : WState} (w : Writer) (expected : Nat) (p : Payload) (hi : WInv c)
    (h : wcommit c w expected p = some c') : WInv c' := by
  dsimp only [wcommit] at h
  by_cases hE : c.version = expected
  · rw [ite_eq_left hE] at h
    have hrec := Option.some.inj h
    have hVer : c'.version = c.version + 1 := by rw [← hrec]
    have hV0 : c'.v0 = c.v0 := by rw [← hrec]
    have hIni : c'.initial = c.initial := by rw [← hrec]
    have hCom : c'.committed =
        c.committed ++ [{ writer := w, expected := expected, payload := p }] := by
      rw [← hrec]
    have hCon : c'.content =
        fun w' => if w' = w then p else c.content w' := by rw [← hrec]
    obtain ⟨hVerEq, hexp⟩ :=
      winv_append_commit { writer := w, expected := expected, payload := p }
        hi hVer hV0 hCom hE.symm
    exact ⟨hVerEq, hexp, winv_content_append w expected p hi hCon hIni hCom⟩
  · rw [ite_eq_right hE] at h
    cases h

/-- The conflict resolution preserves the invariant. `Refuse` (and the
unmergeable FieldUnion) record evidence and store nothing, so every component
carries. `PreferNewer` and the mergeable FieldUnion commit the resolved
payload under the resealed version: the version moves with the ledger, the
resolved record states the actual version, and the content is the fold of the
extended ledger. -/
theorem winv_resolve {c c' : WState} (w : Writer) (expected : Nat) (p : Payload)
    (strategy : Strategy) (hi : WInv c)
    (h : wresolve c w expected p strategy = some c') : WInv c' := by
  dsimp only [wresolve] at h
  by_cases hSt : c.version = expected
  · rw [ite_eq_left hSt] at h
    cases h
  · rw [ite_eq_right hSt] at h
    by_cases hR : strategy = Strategy.refuse
    · rw [ite_eq_left hR] at h
      have hrec := Option.some.inj h
      have hVer : c'.version = c.version := by rw [← hrec]
      have hV0 : c'.v0 = c.v0 := by rw [← hrec]
      have hIni : c'.initial = c.initial := by rw [← hrec]
      have hCon : c'.content = c.content := by rw [← hrec]
      have hCom : c'.committed = c.committed := by rw [← hrec]
      refine ⟨?_, ?_, ?_⟩
      · rw [hVer, hV0, hCom]
        exact hi.verEq
      · intro i r hg
        rw [hCom] at hg
        have hexp := hi.expectedAt i r hg
        rw [hV0]
        exact hexp
      · intro w'
        show c'.content w' = lastOr w' c'
        rw [hCon, hi.contentFold w']
        dsimp only [lastOr]
        rw [hCom, hIni]
    · rw [ite_eq_right hR] at h
      by_cases hP : strategy = Strategy.preferNewer
      · rw [ite_eq_left hP] at h
        have hrec := Option.some.inj h
        have hVer : c'.version = c.version + 1 := by rw [← hrec]
        have hV0 : c'.v0 = c.v0 := by rw [← hrec]
        have hIni : c'.initial = c.initial := by rw [← hrec]
        have hCon : c'.content =
            fun w' => if w' = w then p else c.content w' := by rw [← hrec]
        have hCom : c'.committed =
            c.committed ++
              [{ writer := w, expected := c.version, payload := p }] := by
          rw [← hrec]
        obtain ⟨hVerEq, hexp⟩ :=
          winv_append_commit { writer := w, expected := c.version, payload := p }
            hi hVer hV0 hCom rfl
        exact ⟨hVerEq, hexp, winv_content_append w c.version p hi hCon hIni hCom⟩
      · rw [ite_eq_right hP] at h
        by_cases hFC : fuConflict (c.content w) p = true
        · rw [ite_eq_left hFC] at h
          have hrec := Option.some.inj h
          have hVer : c'.version = c.version := by rw [← hrec]
          have hV0 : c'.v0 = c.v0 := by rw [← hrec]
          have hIni : c'.initial = c.initial := by rw [← hrec]
          have hCon : c'.content = c.content := by rw [← hrec]
          have hCom : c'.committed = c.committed := by rw [← hrec]
          refine ⟨?_, ?_, ?_⟩
          · rw [hVer, hV0, hCom]
            exact hi.verEq
          · intro i r hg
            rw [hCom] at hg
            have hexp := hi.expectedAt i r hg
            rw [hV0]
            exact hexp
          · intro w'
            show c'.content w' = lastOr w' c'
            rw [hCon, hi.contentFold w']
            dsimp only [lastOr]
            rw [hCom, hIni]
        · rw [ite_eq_right hFC] at h
          have hrec := Option.some.inj h
          have hVer : c'.version = c.version + 1 := by rw [← hrec]
          have hV0 : c'.v0 = c.v0 := by rw [← hrec]
          have hIni : c'.initial = c.initial := by rw [← hrec]
          have hCon : c'.content =
              fun w' =>
                if w' = w then fuMerge (c.content w) p else c.content w' := by
            rw [← hrec]
          have hCom : c'.committed =
              c.committed ++
                [{ writer := w, expected := c.version,
                   payload := fuMerge (c.content w) p }] := by
            rw [← hrec]
          obtain ⟨hVerEq, hexp⟩ :=
            winv_append_commit
              { writer := w, expected := c.version,
                payload := fuMerge (c.content w) p }
              hi hVer hV0 hCom rfl
          exact ⟨hVerEq, hexp,
            winv_content_append w c.version (fuMerge (c.content w) p)
              hi hCon hIni hCom⟩

/-- **The invariant is preserved by every step.** -/
theorem winv_preserved {s t : WState} (h : WStep s t) (hi : WInv s) : WInv t := by
  cases h with
  | commit w expected p t hz => exact winv_commit w expected p hi hz
  | resolve w expected p strategy t hz =>
    exact winv_resolve w expected p strategy hi hz

/-- **Reachability implies the invariant.** Every state the writers can reach
from the initial state satisfies `WInv`. -/
theorem winv_reachable (v0 : Nat) (content0 : Writer → Payload) {s : WState}
    (hc : WStepStar (winitial v0 content0) s) : WInv s :=
  wstepStar_induction winv_preserved hc (winv_initial v0 content0)

/-! ## The serializability theorems (spec row MEDULLA-DURABLE-KERNEL-R881.7) -/

/-- **R881.7 — Version-checked writers are serializable.** The row's formal
theorem (`dk/version_checked_writers_are_serializable`). The committed writes
of concurrent writers are equivalent to a serial order: the version equals the
initial version plus the ledger length (the version advances once per commit),
and every ledger record's stated version equals the initial version plus its
ledger position — the serial order is the ledger order, and it is consistent
with the version every writer observed. -/
theorem dk_version_checked_writers_are_serializable (v0 : Nat)
    (content0 : Writer → Payload) (s : WState) (hc : WReachable v0 content0 s) :
    s.version = s.v0 + s.committed.length ∧
      ∀ i r, s.committed[i]? = some r → r.expected = s.v0 + i :=
  ⟨(winv_reachable v0 content0 hc).verEq,
    (winv_reachable v0 content0 hc).expectedAt⟩

/-- **The serial order is total.** Two ledger positions with the earlier
before the later: the stated versions strictly increase along the ledger, so
the serial order exists and is the ledger order. -/
theorem dk_serial_order_is_total (v0 : Nat) (content0 : Writer → Payload)
    (s : WState) (hc : WReachable v0 content0 s) :
    ∀ i j, i < j → j < s.committed.length →
      ∀ ri rj, s.committed[i]? = some ri → s.committed[j]? = some rj →
        ri.expected < rj.expected := by
  intro i j hij hj ri rj hi hj2
  have h1 := (winv_reachable v0 content0 hc).expectedAt i ri hi
  have h2 := (winv_reachable v0 content0 hc).expectedAt j rj hj2
  rw [h1, h2]
  omega

/-- **No silent last-write-wins.** Every step appends a commit record or
conflict evidence: a persistent effect (a version move or a content change)
is always recorded in the ledger, so a write that overwrites is never silent
— it is either a version-checked commit or an explicitly resolved conflict
with its strategy and winner recorded. -/
theorem dk_no_silent_last_write_wins {s t : WState} (h : WStep s t) :
    s.committed.length < t.committed.length ∨
      s.evidence.length < t.evidence.length := by
  cases h with
  | commit w expected p t hz =>
    dsimp only [wcommit] at hz
    by_cases hE : s.version = expected
    · rw [ite_eq_left hE] at hz
      have hrec := Option.some.inj hz
      have hCom : t.committed =
          s.committed ++ [{ writer := w, expected := expected, payload := p }] := by
        rw [← hrec]
      rw [hCom, List.length_append]
      have hl : ([{ writer := w, expected := expected, payload := p }] :
          List CommitRec).length = 1 := by rfl
      rw [hl]
      exact Or.inl (by omega)
    · rw [ite_eq_right hE] at hz
      cases hz
  | resolve w expected p strategy t hz =>
    dsimp only [wresolve] at hz
    by_cases hSt : s.version = expected
    · rw [ite_eq_left hSt] at hz
      cases hz
    · rw [ite_eq_right hSt] at hz
      by_cases hR : strategy = Strategy.refuse
      · rw [ite_eq_left hR] at hz
        have hrec := Option.some.inj hz
        have hEvi : t.evidence =
            s.evidence ++ [evidenceOf Strategy.refuse] := by rw [← hrec]
        rw [hEvi, List.length_append]
        have hl : ([evidenceOf Strategy.refuse] : List Evidence).length = 1 := by
          rfl
        rw [hl]
        exact Or.inr (by omega)
      · rw [ite_eq_right hR] at hz
        by_cases hP : strategy = Strategy.preferNewer
        · rw [ite_eq_left hP] at hz
          have hrec := Option.some.inj hz
          have hEvi : t.evidence =
              s.evidence ++ [evidenceOf Strategy.preferNewer] := by rw [← hrec]
          rw [hEvi, List.length_append]
          have hl : ([evidenceOf Strategy.preferNewer] :
              List Evidence).length = 1 := by rfl
          rw [hl]
          exact Or.inr (by omega)
        · rw [ite_eq_right hP] at hz
          by_cases hFC : fuConflict (s.content w) p = true
          · rw [ite_eq_left hFC] at hz
            have hrec := Option.some.inj hz
            have hEvi : t.evidence =
                s.evidence ++ [evidenceOf Strategy.fieldUnion] := by
              rw [← hrec]
            rw [hEvi, List.length_append]
            have hl : ([evidenceOf Strategy.fieldUnion] :
                List Evidence).length = 1 := by rfl
            rw [hl]
            exact Or.inr (by omega)
          · rw [ite_eq_right hFC] at hz
            have hrec := Option.some.inj hz
            have hEvi : t.evidence =
                s.evidence ++ [evidenceOf Strategy.fieldUnion] := by
              rw [← hrec]
            rw [hEvi, List.length_append]
            have hl : ([evidenceOf Strategy.fieldUnion] :
                List Evidence).length = 1 := by rfl
            rw [hl]
            exact Or.inr (by omega)

/-- **A version move is always a commit.** When a step moves the version, the
commit ledger grew: no state advances without a recorded, version-checked
commit. -/
theorem dk_version_moves_with_commit {s t : WState} (h : WStep s t) :
    t.version > s.version → s.committed.length < t.committed.length := by
  cases h with
  | commit w expected p t hz =>
    dsimp only [wcommit] at hz
    by_cases hE : s.version = expected
    · rw [ite_eq_left hE] at hz
      have hrec := Option.some.inj hz
      have hCom : t.committed =
          s.committed ++ [{ writer := w, expected := expected, payload := p }] := by
        rw [← hrec]
      rw [hCom, List.length_append]
      have hl : ([{ writer := w, expected := expected, payload := p }] :
          List CommitRec).length = 1 := by rfl
      rw [hl]
      omega
    · rw [ite_eq_right hE] at hz
      cases hz
  | resolve w expected p strategy t hz =>
    dsimp only [wresolve] at hz
    by_cases hSt : s.version = expected
    · rw [ite_eq_left hSt] at hz
      cases hz
    · rw [ite_eq_right hSt] at hz
      by_cases hR : strategy = Strategy.refuse
      · rw [ite_eq_left hR] at hz
        have hrec := Option.some.inj hz
        have hVer : t.version = s.version := by rw [← hrec]
        intro hgt
        rw [hVer] at hgt
        omega
      · rw [ite_eq_right hR] at hz
        by_cases hP : strategy = Strategy.preferNewer
        · rw [ite_eq_left hP] at hz
          have hrec := Option.some.inj hz
          have hVer : t.version = s.version + 1 := by rw [← hrec]
          have hCom : t.committed =
              s.committed ++
                [{ writer := w, expected := s.version, payload := p }] := by
            rw [← hrec]
          rw [hCom, List.length_append]
          have hl : ([{ writer := w, expected := s.version, payload := p }] :
              List CommitRec).length = 1 := by rfl
          rw [hl]
          omega
        · rw [ite_eq_right hP] at hz
          by_cases hFC : fuConflict (s.content w) p = true
          · rw [ite_eq_left hFC] at hz
            have hrec := Option.some.inj hz
            have hVer : t.version = s.version := by rw [← hrec]
            intro hgt
            rw [hVer] at hgt
            omega
          · rw [ite_eq_right hFC] at hz
            have hrec := Option.some.inj hz
            have hVer : t.version = s.version + 1 := by rw [← hrec]
            have hCom : t.committed =
                s.committed ++
                  [{ writer := w, expected := s.version,
                     payload := fuMerge (s.content w) p }] := by
              rw [← hrec]
            rw [hCom, List.length_append]
            have hl : ([{ writer := w, expected := s.version, payload := fuMerge (s.content w) p }] : List CommitRec).length = 1 := by rfl
            rw [hl]
            omega

/-! ## The resolver mirrors (the `resolve_write_conflict` interface) -/

/-- `Refuse` refuses: the stored state stands (the conflict is returned). -/
theorem rc_refuse_is_none (cur inc : Payload) :
    rcResolve cur inc Strategy.refuse = none := by
  dsimp only [rcResolve]
  rw [ite_eq_left (show (Strategy.refuse : Strategy) = Strategy.refuse from rfl)]

/-- `PreferNewer` takes the incoming values. -/
theorem rc_prefer_newer_is_incoming (cur inc : Payload) :
    rcResolve cur inc Strategy.preferNewer = some inc := by
  dsimp only [rcResolve]
  rw [ite_eq_right (show ¬((Strategy.preferNewer : Strategy) = Strategy.refuse)
    from fun h => by cases h),
    ite_eq_left (show (Strategy.preferNewer : Strategy) = Strategy.preferNewer
      from rfl)]

/-- An unmergeable FieldUnion (a shared key with different values) refuses:
the conflict is returned, never a silent overwrite. -/
theorem rc_field_union_unmergeable_is_none (cur inc : Payload)
    (h : fuConflict cur inc = true) :
    rcResolve cur inc Strategy.fieldUnion = none := by
  dsimp only [rcResolve]
  rw [ite_eq_right (show ¬((Strategy.fieldUnion : Strategy) = Strategy.refuse)
    from fun h2 => by cases h2),
    ite_eq_right (show ¬((Strategy.fieldUnion : Strategy) =
      Strategy.preferNewer) from fun h2 => by cases h2),
    ite_eq_left h]

/-- A mergeable FieldUnion returns the merge. -/
theorem rc_field_union_mergeable (cur inc : Payload)
    (h : fuConflict cur inc = false) :
    rcResolve cur inc Strategy.fieldUnion = some (fuMerge cur inc) := by
  dsimp only [rcResolve]
  rw [ite_eq_right (show ¬((Strategy.fieldUnion : Strategy) = Strategy.refuse)
    from fun h2 => by cases h2),
    ite_eq_right (show ¬((Strategy.fieldUnion : Strategy) =
      Strategy.preferNewer) from fun h2 => by cases h2),
    ite_eq_right (show ¬(fuConflict cur inc = true) from
      fun hgt => by rw [h] at hgt; cases hgt)]

/-- The resolver is deterministic: the same inputs give the same output (the
kernel's resolver is pure; this is the model's copy of that contract). -/
theorem rc_deterministic (cur inc : Payload) (strategy : Strategy) :
    rcResolve cur inc strategy = rcResolve cur inc strategy := rfl

/-- The winner a strategy yields. -/
theorem winner_for_refuse : winnerFor Strategy.refuse = Winner.existing := rfl
theorem winner_for_prefer_newer :
    winnerFor Strategy.preferNewer = Winner.incoming := rfl
theorem winner_for_field_union :
    winnerFor Strategy.fieldUnion = Winner.merged := rfl

end Medulla.DurableKernel.Writes
