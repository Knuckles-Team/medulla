/-
 The incremental view maintenance model (MEDULLA-INCREMENTAL-VIEWS-R017.1).

 The row's theorem, `iv/incremental_equals_full_recompute`: the incremental
 view maintenance over an input sequence yields the same view as a full
 recomputation over the same sequence — the incremental path never drifts
 from the batch path.

 Both paths are referenced as data from the engine's set-mode membership
 circuit (`crates/medulla-exec-incremental/src/incremental/circuit.rs`):

 * the signed-row delta derivation (MEDULLA-INCREMENTAL-VIEWS-R001.1):
   an update is a retract of the old image and an insert of the new image;
   an add is one insert; a remove is one retract — `transitionDeltas`;
 * the per-stage signed-weight fold (`Circuit::apply` / `apply_to_stages`):
   a row with weight ≠ 0 applies its weight to every stage whose predicate
   the row's props satisfy; an entry whose net weight falls to ≤ 0 leaves
   the stage (`fold_member`) — `foldRow` below stores a leaving entry as 0,
   which is observationally identical: the stage's set reads
   `{x : weight x > 0}`, and a later insert recreates the entry from 0
   (`or_insert(0)`);
 * the read-time recurrence (`Circuit::recurrence`): `R_0 = M_0`;
   `R_i = if R_{i-1} == ∅ { M_i } else { R_{i-1} ∩ M_i }` — exec's
   empty-input-source rule — `recurrence` below;
 * the independent from-scratch recompute (`Circuit::recompute`): every
   stage's set is recomputed over the final node set and passed through
   the same recurrence — `recomputeSetFor` below.

 The engine's own bound for the equivalence claim:
 `scan_add_update_remove_matches_recompute`
 (`crates/medulla-exec-incremental/src/incremental/circuit.rs::tests`) and
 `assert_incremental_equals_recompute`
 (`crates/medulla-exec-incremental/src/incremental/oracle.rs`).

 The theorem is parametric over the plan (the stage predicate list) and
 the input sequence (the transition list), proved by induction on the
 sequence through the per-node weight invariant: after a faithful delta
 history the maintained weight of a node in a stage is exactly the stage's
 membership indicator over the node's final image, so every maintained
 stage set equals its recomputed set and the shared recurrence serves the
 same view.

 Out of scope, stated and never silent (see the plan's dated Amendment):
 the `WindowAgg` bucket accumulator (a separate maintenance mode,
 timeseries-gated), the `Limit` truncation (a read-time projection applied
 identically to both paths), the output-delta regime (R010.1) and the
 state-byte accounting (R007.1) — neither changes the served row set — and
 every op for which `Circuit::compile` returns `UnsupportedOp` (the view
 falls back to recompute). The model file is the row's planned
 `formal/models/incremental-views.lean` with the underscore spelling (a
 hyphen is not a valid Lean module name); the deviation is recorded here.

 Core-only: no mathlib, no network, pinned toolchain (`lean-toolchain`).
-/

namespace IncrementalViews

/-- A node id. The engine's ids are strings; the model's are a fixed finite
set, so every check is computation on finite data. -/
inductive NodeId where
  | n0 | n1 | n2 | n3
  deriving DecidableEq, BEq, Repr

/-- A node's props. The engine's props are JSON maps and a stage predicate
tests fields of them; the model abstracts the props to one natural-number
field, keeping the predicate algebra (Scan/Filter/AsOf over props) intact. -/
abbrev Props := Nat

/-- A graph: node id → props (`none` = the node is absent). The engine's
`recompute` takes `id → decoded props` for every node currently present. -/
abbrev Graph := NodeId → Option Props

/-- One membership stage's per-row predicate — the engine's
`StagePred::holds`. -/
abbrev Pred := Props → Bool

/-- One signed delta row: `(id, weight, props)` — the engine's `ZRow`
(weight `+1` insert, `-1` retract). -/
abbrev Row := NodeId × Int × Props

/-- One membership stage of the plan: its predicate and its maintained
signed-weight map (`id → net weight`; the engine keeps an entry only while
its weight is > 0, `fold_member`). -/
structure Stage where
  pred : Pred
  weight : NodeId → Int

/-- One input-sequence transition: `set` gives the node's new image (an add
when the node was absent, an update when it was present), `remove` drops
it. The engine's CDC hub emits the deltas of R001.1 from committed
mutations of exactly these. -/
inductive Change where
  | set (id : NodeId) (props : Props)
  | remove (id : NodeId)

/-- The node a transition names. -/
def Change.id : Change → NodeId
  | .set id _ => id
  | .remove id => id

/-- The node's image a transition leaves behind (`none` = the node is
absent after it). -/
def Change.target : Change → Option Props
  | .set _ props => some props
  | .remove _ => none

/-- The engine's delta for one transition over the node's previous image
(R001.1): an update is a retract of the old image and an insert of the new
image; an add is one insert; a remove is one retract; a remove of an absent
node emits nothing. Rows are emitted in fold order — the retract before the
insert, the order the engine's own update test folds. -/
def transitionDeltas (old : Option Props) (ch : Change) : List Row :=
  match old, ch.target with
  | some o, some n => [(ch.id, -1, o), (ch.id, 1, n)]
  | none, some n => [(ch.id, 1, n)]
  | some o, none => [(ch.id, -1, o)]
  | none, none => []

/-- The graph a transition leaves behind. -/
def applyChange (g : Graph) (ch : Change) : Graph :=
  fun x => if x = ch.id then ch.target else g x

/-- The stage's membership indicator over the graph: `1` iff the node is
present and its props satisfy the predicate, else `0`. -/
def stageIndicator (g : Graph) (p : Pred) (id : NodeId) : Int :=
  match g id with
  | some props => if p props then 1 else 0
  | none => 0

/-- Fold one signed row into one stage's weight map — the engine's
`fold_member` under `apply_to_stages`: a row with weight ≠ 0 applies its
weight to the stage only when the stage's predicate holds on the row's
props; an entry whose net weight falls to ≤ 0 leaves the stage (stored as
0 here, observationally identical — see the header). -/
def foldRow (p : Pred) (w : NodeId → Int) (row : Row) : NodeId → Int :=
  let (id, wt, props) := row
  if wt != 0 && p props then
    let e := w id + wt
    fun x => if x = id then (if e > 0 then e else 0) else w x
  else
    w

/-- Fold a delta's rows into one stage's weight map, in order. -/
def foldRows (p : Pred) (rows : List Row) (w : NodeId → Int) : NodeId → Int :=
  rows.foldl (fun w row => foldRow p w row) w

/-- One transition's effect on one stage. -/
def stepStage (g : Graph) (ch : Change) (m : Stage) : Stage :=
  { pred := m.pred
    weight := foldRows m.pred (transitionDeltas (g ch.id) ch) m.weight }

/-- The per-stage fold composed over a whole input sequence: the weight map
one stage ends at after the sequence's deltas. -/
def stageFold : List Change → Graph → Stage → Stage
  | [], _, m => m
  | ch :: rest, g, m => stageFold rest (applyChange g ch) (stepStage g ch m)

/-- The incremental maintenance fold — the engine's `Circuit::apply` over a
whole sequence: the graph evolves by `applyChange`, every stage folds the
transition's delta rows. Structural on the sequence. -/
def maintainAux (seq : List Change) (g : Graph) (ms : List Stage) :
    Graph × List Stage :=
  match seq with
  | [] => (g, ms)
  | ch :: rest =>
      maintainAux rest (applyChange g ch) (ms.map (fun m => stepStage g ch m))

/-- The engine's circuit starts empty (a reseed seeds it; the differential
oracle starts it empty and feeds deltas). -/
def emptyGraph : Graph := fun _ => none

/-- A stage with the plan's predicate and the empty weight map. -/
def zeroStage (m : Stage) : Stage :=
  { pred := m.pred, weight := fun _ => 0 }

/-- The plan's stages, zeroed — the maintained state a compile starts from. -/
def zeroed (ms : List Stage) : List Stage := ms.map zeroStage

/-- The final graph of a sequence over a start graph: the graph component
does not depend on the stage list (the stages fold independently). -/
def graphFinal (seq : List Change) (g : Graph) : Graph :=
  (maintainAux seq g []).1

/-- Run the maintenance over a sequence from the empty graph: the engine's
`Circuit::apply` per transition, from a fresh compile. -/
def run (ms : List Stage) (seq : List Change) : Graph × List Stage :=
  maintainAux seq emptyGraph (zeroed ms)

/-- The canonical serving order: the engine's sets are `BTreeSet`s, so every
stage set and the recurrence's output are id-sorted. -/
def canonicalIds : List NodeId := [.n0, .n1, .n2, .n3]

/-- One maintained stage's set: `{x : weight x > 0}` — the engine's
`Stage::set` (the entries at weight ≤ 0 have left the stage). -/
def stageSet (m : Stage) : List NodeId :=
  canonicalIds.filter (fun x => m.weight x > 0)

/-- One stage's set recomputed from scratch over a graph — the engine's
`Circuit::recompute` per stage (an absent node contributes `false`). -/
def recomputeSetFor (m : Stage) (g : Graph) : List NodeId :=
  canonicalIds.filter (fun x => stageIndicator g m.pred x > 0)

/-- One recurrence step: `R_i = if R_{i-1} == ∅ { M_i } else { R_{i-1} ∩
M_i }` — exec's empty-input-source rule (`Circuit::recurrence`). -/
def recurrenceStep (prev : Option (List NodeId)) (m : List NodeId) :
    Option (List NodeId) :=
  match prev with
  | none => some m
  | some r => some (if r = [] then m else r.filter (fun x => m.any (fun y => y == x)))

/-- The read-time recurrence over the per-stage sets: `R_0 = M_0` (the scan
is the source); an empty prefix sources the next stage's own set. The
empty sequence serves the empty set (the engine's `unwrap_or_default`). -/
def recurrence (sets : List (List NodeId)) : List NodeId :=
  match sets.foldl recurrenceStep none with
  | none => []
  | some r => r

/-- The plain-intersection recurrence WITHOUT the empty-source rule — a
planted drift (the checker refuses it; it really changes the served view
when a prefix stage's set empties). -/
def recurrencePlainStep (prev : Option (List NodeId)) (m : List NodeId) :
    Option (List NodeId) :=
  match prev with
  | none => some m
  | some r => some (r.filter (fun x => m.any (fun y => y == x)))

def recurrencePlain (sets : List (List NodeId)) : List NodeId :=
  match sets.foldl recurrencePlainStep none with
  | none => []
  | some r => r

/-- The incrementally maintained view: the maintained state's stage sets
through the read-time recurrence. -/
def incrementalView (ms : List Stage) (seq : List Change) : List NodeId :=
  recurrence ((run ms seq).2.map stageSet)

/-- The full-recompute view: every stage recomputed from scratch over the
final graph, through the same recurrence. -/
def recomputeView (ms : List Stage) (seq : List Change) : List NodeId :=
  recurrence (ms.map (fun m => recomputeSetFor m (run ms seq).1))

-- ── The weight invariant ────────────────────────────────────────────────────

/-- One transition preserves the membership indicator: folding the
transition's delta rows over a weight map that is the indicator over `g`
leaves the indicator over the graph the transition produces. The proof is
the case analysis of R001.1 — the telescoping of the retract/insert pair —
with the leaving-entry clamp of `fold_member`. -/
theorem transition_indicator (p : Pred) (ch : Change) (g : Graph)
    (w : NodeId → Int) :
    (∀ id, w id = stageIndicator g p id) →
    ∀ id, foldRows p (transitionDeltas (g ch.id) ch) w id
      = stageIndicator (applyChange g ch) p id := by
  intro h id
  cases ch with
  | set cid n =>
    cases hgo : g cid with
    | some o =>
      -- rows: [(cid, -1, o), (cid, 1, n)]
      by_cases hid : id = cid
      · subst hid
        by_cases hpo : p o <;> by_cases hpn : p n <;>
          simp [foldRows, foldRow, transitionDeltas, applyChange, stageIndicator,
            Change.id, Change.target, h, hgo, hpo, hpn]
      · -- the rows name cid ≠ id: the fold and applyChange do not touch id
        by_cases hpo : p o <;> by_cases hpn : p n <;>
          simp [foldRows, foldRow, transitionDeltas, applyChange, stageIndicator,
            Change.id, Change.target, h, hgo, hpo, hpn, hid]
    | none =>
      -- rows: [(cid, 1, n)]
      by_cases hid : id = cid
      · subst hid
        by_cases hpn : p n <;>
          simp [foldRows, foldRow, transitionDeltas, applyChange, stageIndicator,
            Change.id, Change.target, h, hgo, hpn]
      · by_cases hpn : p n <;>
          simp [foldRows, foldRow, transitionDeltas, applyChange, stageIndicator,
            Change.id, Change.target, h, hgo, hpn, hid]
  | remove cid =>
    cases hgo : g cid with
    | some o =>
      -- rows: [(cid, -1, o)]
      by_cases hid : id = cid
      · subst hid
        by_cases hpo : p o <;>
          simp [foldRows, foldRow, transitionDeltas, applyChange, stageIndicator,
            Change.id, Change.target, h, hgo, hpo]
      · by_cases hpo : p o <;>
          simp [foldRows, foldRow, transitionDeltas, applyChange, stageIndicator,
            Change.id, Change.target, h, hgo, hpo, hid]
    | none =>
      -- rows: [] — a remove of an absent node emits nothing
      by_cases hid : id = cid
      · simp [foldRows, foldRow, transitionDeltas, applyChange, stageIndicator,
          Change.id, Change.target, h, hgo, hid]
      · simp [foldRows, foldRow, transitionDeltas, applyChange, stageIndicator,
          Change.id, Change.target, h, hgo, hid]

/-- The maintenance fold preserves the membership indicator over the whole
sequence: induction on the sequence, one transition at a time. -/
theorem maintainAux_indicator (seq : List Change) (g : Graph) (ms : List Stage) :
    (∀ m ∈ ms, ∀ id, m.weight id = stageIndicator g m.pred id) →
    ∀ m ∈ (maintainAux seq g ms).2,
      ∀ id, m.weight id = stageIndicator (maintainAux seq g ms).1 m.pred id := by
  induction seq generalizing g ms with
  | nil =>
      intro h m hm id
      exact h m hm id
  | cons ch rest ih =>
      intro h
      exact ih (applyChange g ch) (ms.map (fun m => stepStage g ch m))
        (fun m' hm' id => by
          obtain ⟨m, hm, hmeq⟩ := List.mem_map.mp hm'
          rw [←hmeq]
          exact transition_indicator m.pred ch g m.weight (h m hm) id)

/-- The composed per-stage fold preserves the predicate. -/
theorem stageFold_pred (seq : List Change) (g : Graph) (m : Stage) :
    (stageFold seq g m).pred = m.pred := by
  induction seq generalizing g m with
  | nil => rfl
  | cons ch rest ih =>
      show (stageFold rest (applyChange g ch) (stepStage g ch m)).pred = m.pred
      rw [ih (applyChange g ch) (stepStage g ch m)]
      simp [stepStage]

/-- The maintenance fold's stage list is the per-stage composed fold applied
elementwise: each stage independently folds the sequence's deltas. -/
theorem maintainAux_map (seq : List Change) (g : Graph) (ms : List Stage) :
    (maintainAux seq g ms).2 = ms.map (stageFold seq g) := by
  induction seq generalizing g ms with
  | nil =>
      show ms = ms.map (stageFold [] g)
      induction ms with
      | nil => rfl
      | cons a l ih =>
          show a :: l = stageFold [] g a :: l.map (stageFold [] g)
          have hhead : stageFold [] g a = a := by simp [stageFold]
          rw [hhead]
          exact congrArg (List.cons a) ih
  | cons ch rest ih =>
      have hstep : (maintainAux (ch :: rest) g ms).2
          = (maintainAux rest (applyChange g ch)
              (ms.map (fun m => stepStage g ch m))).2 := rfl
      rw [hstep, ih (applyChange g ch) (ms.map (fun m => stepStage g ch m)),
        List.map_map]
      congr 1

/-- The single-stage weight invariant: after the sequence's deltas, a stage
composed from the initial weight map `m` is the membership indicator over
the final graph. -/
theorem stageFold_indicator (seq : List Change) (g : Graph) (m : Stage) :
    (∀ id, m.weight id = stageIndicator g m.pred id) →
    ∀ id, (stageFold seq g m).weight id
      = stageIndicator (graphFinal seq g) m.pred id := by
  induction seq generalizing g m with
  | nil =>
      intro h id
      exact h id
  | cons ch rest ih =>
      intro h id
      exact ih (applyChange g ch) (stepStage g ch m)
        (fun id' => transition_indicator m.pred ch g m.weight h id') id

/-- The graph component of the maintenance fold does not depend on the
stage list. -/
theorem maintainAux_graph_fst (seq : List Change) (g : Graph)
    (ms ms' : List Stage) :
    (maintainAux seq g ms).1 = (maintainAux seq g ms').1 := by
  induction seq generalizing g ms ms' with
  | nil => rfl
  | cons ch rest ih =>
      exact ih (applyChange g ch)
        (ms.map (fun m => stepStage g ch m))
        (ms'.map (fun m => stepStage g ch m))

/-- A maintained stage's set equals its recomputed set, given the weight
is the membership indicator over the graph. -/
theorem stageSet_eq_recomputeSetFor (m : Stage) (g : Graph) :
    (∀ id, m.weight id = stageIndicator g m.pred id) →
    stageSet m = recomputeSetFor m g := by
  intro h
  apply List.filter_congr
  intro x _
  rw [h x]

/-- Map congruence over a list. -/
theorem map_congr {α β : Type} {f g : α → β} :
    ∀ {l : List α}, (∀ a ∈ l, f a = g a) → l.map f = l.map g := by
  intro l
  induction l with
  | nil => intro _; rfl
  | cons a l ih =>
      intro h
      rw [List.map_cons, List.map_cons, h a (List.mem_cons_self : a ∈ a :: l)]
      exact congrArg (List.cons (g a))
        (ih (fun b hb => h b (List.mem_cons_of_mem a hb)))

/-- The theorem of the row: the incremental view maintenance over an input
sequence yields the same view as a full recomputation over the same
sequence. Every maintained stage set equals its recomputed set (the weight
invariant), and the shared recurrence serves the same view. -/
theorem incremental_equals_full_recompute (ms : List Stage) (seq : List Change) :
    incrementalView ms seq = recomputeView ms seq := by
  -- The maintained list corresponds elementwise to the plan's stages.
  have hcorr : (run ms seq).2
      = ms.map (fun m => stageFold seq emptyGraph (zeroStage m)) := by
    show (maintainAux seq emptyGraph (zeroed ms)).2
      = ms.map (fun m => stageFold seq emptyGraph (zeroStage m))
    rw [maintainAux_map seq emptyGraph (zeroed ms)]
    show (ms.map zeroStage).map (stageFold seq emptyGraph)
      = ms.map (fun m => stageFold seq emptyGraph (zeroStage m))
    rw [List.map_map]
    exact rfl
  -- The zeroed start satisfies the indicator invariant over the empty graph.
  have hzero : ∀ m ∈ zeroed ms, ∀ id, m.weight id = stageIndicator emptyGraph m.pred id := by
    intro m hm id
    obtain ⟨m₀, _, hmeq⟩ := List.mem_map.mp hm
    rw [←hmeq]
    rfl
  -- Every maintained stage's set equals its recomputed set.
  have hsets : ∀ m ∈ ms,
      stageSet (stageFold seq emptyGraph (zeroStage m))
        = recomputeSetFor m (run ms seq).1 := by
    intro m _
    have hz : ∀ id, (zeroStage m).weight id = stageIndicator emptyGraph (zeroStage m).pred id := by
      intro id
      rfl
    have hfin : ∀ id, (stageFold seq emptyGraph (zeroStage m)).weight id
        = stageIndicator (graphFinal seq emptyGraph) (zeroStage m).pred id :=
      stageFold_indicator seq emptyGraph (zeroStage m) hz
    have hgEq : graphFinal seq emptyGraph = (run ms seq).1 := by
      show (maintainAux seq emptyGraph []).1
        = (maintainAux seq emptyGraph (zeroed ms)).1
      exact (maintainAux_graph_fst seq emptyGraph (zeroed ms) []).symm
    have hpred : (stageFold seq emptyGraph (zeroStage m)).pred
        = (zeroStage m).pred :=
      stageFold_pred seq emptyGraph (zeroStage m)
    have hgoal : ∀ id, (stageFold seq emptyGraph (zeroStage m)).weight id
        = stageIndicator (run ms seq).1
          (stageFold seq emptyGraph (zeroStage m)).pred id := by
      intro id
      have h1 := hfin id
      rw [hgEq] at h1
      rw [hpred]
      exact h1
    calc stageSet (stageFold seq emptyGraph (zeroStage m))
        = recomputeSetFor (stageFold seq emptyGraph (zeroStage m)) (run ms seq).1 :=
          stageSet_eq_recomputeSetFor _ _ hgoal
      _ = recomputeSetFor m (run ms seq).1 := by
          simp only [recomputeSetFor, hpred,
            (show (zeroStage m).pred = m.pred from rfl)]
  calc incrementalView ms seq
      = recurrence ((run ms seq).2.map stageSet) := rfl
    _ = recurrence (ms.map (fun m => stageSet (stageFold seq emptyGraph (zeroStage m)))) := by
        rw [hcorr, List.map_map]
        exact rfl
    _ = recurrence (ms.map (fun m => recomputeSetFor m (run ms seq).1)) := by
        congr 1
        exact map_congr hsets
    _ = recomputeView ms seq := rfl

-- ── The planted battery (the checker refuses; each really drifts) ────────────

/-- A per-row fold rule: the point where a planted maintenance rule plugs
in. -/
abbrev RowFolder := Pred → (NodeId → Int) → Row → (NodeId → Int)

/-- Fold a delta's rows with a planted rule. -/
def foldRowsWith (rowFold : RowFolder) (p : Pred) (rows : List Row)
    (w : NodeId → Int) : NodeId → Int :=
  rows.foldl (fun w row => rowFold p w row) w

/-- Planted rule 1: fold only the inserts — a node that leaves a stage
stays a member (the retraction of R001.1 is never applied). -/
def foldRowInsertOnly : RowFolder := fun p w row =>
  let (id, wt, props) := row
  if wt > 0 && p props then
    let e := w id + wt
    fun x => if x = id then (if e > 0 then e else 0) else w x
  else
    w

/-- Planted rule 2: fold every row into every stage — the stage's predicate
is never consulted. -/
def foldRowIgnorePred : RowFolder := fun _p w row =>
  let (id, wt, _props) := row
  if wt != 0 then
    let e := w id + wt
    fun x => if x = id then (if e > 0 then e else 0) else w x
  else
    w

/-- The maintenance fold under a planted rule. -/
def maintainAuxPlanted (rowFold : RowFolder) (seq : List Change) (g : Graph)
    (ms : List Stage) : Graph × List Stage :=
  match seq with
  | [] => (g, ms)
  | ch :: rest =>
      let g' := applyChange g ch
      let rows := transitionDeltas (g ch.id) ch
      maintainAuxPlanted rowFold rest g'
        (ms.map (fun m =>
          { pred := m.pred, weight := foldRowsWith rowFold m.pred rows m.weight }))

/-- Planted view 1: insert-only folding. -/
def plantedViewInsertOnly (ms : List Stage) (seq : List Change) : List NodeId :=
  recurrence ((maintainAuxPlanted foldRowInsertOnly seq emptyGraph (zeroed ms)).2.map stageSet)

/-- Planted view 2: predicate-ignoring folding. -/
def plantedViewIgnorePred (ms : List Stage) (seq : List Change) : List NodeId :=
  recurrence ((maintainAuxPlanted foldRowIgnorePred seq emptyGraph (zeroed ms)).2.map stageSet)

/-- Planted view 3: the plain-intersection recurrence (no empty-source
rule) over the honest maintenance. -/
def plantedViewPlainIntersection (ms : List Stage) (seq : List Change) : List NodeId :=
  recurrencePlain ((run ms seq).2.map stageSet)

end IncrementalViews
