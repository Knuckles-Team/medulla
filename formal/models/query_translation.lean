/-
MEDULLA-FEDERATED-QUERY-R757.2 — the query-translation model.

`fq/translation_equivalence`: translating a query between the supported
query languages and executing the translation returns the same answer
set as executing the original.

What is modelled (scope stated in the row text and the plan's dated
amendment, 2026-12-14): the engine's deterministic cross-language
query translation — the openCypher → SPARQL SELECT compilation of
`compile_view_query`/`compile_view_statement`
(`crates/medulla-cypher/src/cypher/virtual_view.rs`), whose
answer-preservation the engine's own `pattern_pushes_join`
(`crates/medulla-cypher/src/cypher/tests/virtual_view.rs`) states by
executing the compiled translation over a graph view. The translation
is referenced as data (`compile` below). The modelled subset is the
compile's accepted boundary: a single non-optional MATCH (a path),
explicit pattern-node labels, typed relationships, Right/Left
direction, WHERE property comparisons, RETURN node projections and an
optional LIMIT; node property patterns compile to equality filters.

Out of scope, stated and never silent: NL→UQL (planner-driven, not a
fixed translation — the R058.8 reasoning), the UQL text↔plan
round-trip (within one language, gated by R728's exhaustive
round-trip tests), variable-length paths (path expansion), and every
shape the compile refuses before translating (OPTIONAL MATCH, WITH,
UNWIND, CALL, RETURN star/DISTINCT/ORDER/SKIP, undirected or untyped
relationships, relationship properties and variables).

The theorem rests on the view's label→class mapping distinguishing
labels (injectivity, `viewDistinguishes`): the engine's
`GraphView.validate` (`crates/medulla-catalog-source-types/src/
virtual_graph_view.rs`) does NOT enforce it, so the condition is
stated in the theorem and never silent.

The model is finite and computational: no mathlib, no network, the
pinned toolchain only. Graphs are abstract (any node list, any label
assignment, any property map, any edge relation keyed by the typed
predicate); the translation is total over the modelled query language.

Per-hop edge correspondence (the engine's convention): a Right hop
(a)-[r:R]->(b) is the triple (a, (classOf L_a, R), b); a Left hop
(a)<-[r:R]-(b) is the triple (b, (classOf L_b, R), a) — the stored
triple is the pattern's direction reversed, and the predicate's class
component names the class of the node at the triple's subject. The
compiled plan's rels carry exactly these predicates, so the edge
constraints agree by construction; the label↔class bridge is where
injectivity is used.

Filename deviation (recorded): the row's planned file name
`formal/models/query-translation.lean` — a hyphen is not a valid Lean
module name, so the module is `query_translation`.
-/

namespace QueryTranslation

-- ── The modelled domains ───────────────────────────────────────────────────

/-- The pattern-node labels of the modelled query language. -/
inductive Label where
  | person
  | org
  | place
  deriving DecidableEq, BEq, Repr

/-- The graph-view classes: the codomain of the view's label→class map. -/
inductive Class where
  | cls0
  | cls1
  | cls2
  deriving DecidableEq, BEq, Repr

/-- The relationship types. -/
inductive RelType where
  | r0
  | r1
  | r2
  deriving DecidableEq, BEq, Repr

/-- Hop direction: the pattern's arrow. -/
inductive Dir where
  | right
  | left
  deriving DecidableEq, BEq, Repr

/-- WHERE property comparisons. -/
inductive CmpOp where
  | eq
  | ne
  | lt
  deriving DecidableEq, BEq, Repr

/-- Property values. -/
inductive Val where
  | nat : Nat → Val
  | str : String → Val
  | bool : Bool → Val
  deriving DecidableEq, Repr

/-- Node identity: the engine's node indices. -/
abbrev NodeId := Nat

/-- The typed predicate of the graph's edge store: a class and a
relationship type, the engine's namespaced predicate as data. -/
structure Pred where
  cls : Class
  rel : RelType

/-- The graph view: the label→class mapping the compile translates
through. -/
structure View where
  classOf : Label → Class

/-- The view distinguishes labels (the theorem's stated condition):
distinct labels have distinct classes. -/
def viewDistinguishes (view : View) : Prop :=
  ∀ l1 l2, view.classOf l1 = view.classOf l2 → l1 = l2

/-- The abstract graph: a node list, a label assignment, a property
map and an edge relation keyed by the typed predicate. -/
structure Graph where
  nodeIds : List NodeId
  labelOf : NodeId → Label
  propOf : NodeId → String → Option Val
  edgeOf : Pred → NodeId → NodeId → Bool

-- ── The modelled query languages ──────────────────────────────────────────

/-- One hop of the pattern: direction, relationship type, and the
target node's label (the compile's explicit-label boundary). -/
structure Hop where
  dir : Dir
  rel : RelType
  label : Label

/-- A WHERE property comparison on a pattern variable (by position). -/
structure Filter where
  pos : NodeId
  prop : String
  op : CmpOp
  val : Val

/-- The openCypher side: the compile's accepted boundary — a start
label, a path of hops, filters, return positions, optional limit. -/
structure Query where
  startLabel : Label
  hops : List Hop
  filters : List Filter
  returns : List NodeId
  limit : Option Nat

/-- One compiled relationship triple: the typed predicate and the
orientation flip (a Left hop's stored triple is the pattern reversed). -/
structure RelTriple where
  p : Pred
  flipped : Bool

/-- The SPARQL side: the compiled plan's shapes — positional type
constraints, relationship triples, filters (shared with the source),
returns (shared) and limit (shared). -/
structure SparqlPlan where
  types : List Class
  rels : List RelTriple
  filters : List Filter
  returns : List NodeId
  limit : Option Nat

-- ── Value comparison ───────────────────────────────────────────────────────

def valEq (a b : Val) : Bool :=
  match a, b with
  | .nat n, .nat m => n == m
  | .str s, .str t => s == t
  | .bool x, .bool y => x == y
  | _, _ => false

def valLt (a b : Val) : Bool :=
  match a, b with
  | .nat n, .nat m => if n < m then true else false
  | _, _ => false

def evalCmp (op : CmpOp) (a b : Val) : Bool :=
  match op with
  | .eq => valEq a b
  | .ne => !valEq a b
  | .lt => valLt a b

def cmpHolds (g : Graph) (f : Filter) (n : NodeId) : Bool :=
  match g.propOf n f.prop with
  | some v => evalCmp f.op v f.val
  | none => false

/-- The filters at one pattern position: the engine compiles WHERE
into per-node FILTER shapes; a filter whose node lacks the property
does not hold. -/
def filtersAt (g : Graph) (fs : List Filter) (i : NodeId) (n : NodeId) :
    Bool :=
  (fs.filter (fun f => f.pos == i)).all (fun f => cmpHolds g f n)

def filtersOk (g : Graph) (fs : List Filter) : NodeId → List NodeId → Bool
  | i, n :: rest => filtersAt g fs i n && filtersOk g fs (i + 1) rest
  | _, [] => true

-- ── Candidate enumeration and projection ──────────────────────────────────

/-- The node at a pattern position (the engine's variable slots). -/
def nodeAt (vs : List NodeId) : NodeId → Option NodeId
  | 0 =>
      match vs with
      | n :: _ => some n
      | [] => none
  | k + 1 =>
      match vs with
      | _ :: rest => nodeAt rest k
      | [] => none

/-- RETURN projections: the compiled plan shares the source's return
positions, so both answer pipelines project identically. -/
def project (rets : List NodeId) (vs : List NodeId) : List NodeId :=
  rets.filterMap (fun i => nodeAt vs i)

/-- All candidate tuples of `m` positions over the node list (the
engine's candidate space for a path of `m` variables). -/
def tuples (m : NodeId) (ns : List NodeId) : List (List NodeId) :=
  match m with
  | 0 => [[]]
  | k + 1 => ns.flatMap (fun n => (tuples k ns).map (fun t => n :: t))

-- ── Evaluation of the two languages over the same candidates ───────────────

/-- The compiled predicate of a hop: the class of the node at the
triple's subject names the predicate. -/
def edgeOk (g : Graph) (view : View) (dir : Dir) (rel : RelType)
    (lFrom lTo : Label) (a b : NodeId) : Bool :=
  match dir with
  | .right => g.edgeOf (Pred.mk (view.classOf lFrom) rel) a b
  | .left => g.edgeOf (Pred.mk (view.classOf lTo) rel) b a

/-- The openCypher side's pattern check: labels and hops consumed
positionally against the candidate tuple. -/
def pathOk (g : Graph) (view : View) (hops : List Hop) (cur : Label) :
    List NodeId → Bool
  | n :: rest =>
      (g.labelOf n == cur) &&
        match hops, rest with
        | [], _ => true
        | ⟨dir, rel, tl⟩ :: hs, m :: rest' =>
            edgeOk g view dir rel cur tl n m &&
              (g.labelOf m == tl) && pathOk g view hs tl (m :: rest')
        | _, [] => false
  | [] => false

/-- The SPARQL side's type check: positional class constraints, the
bridge from the view's injectivity. -/
def typesOk (g : Graph) (view : View) : List Class → List NodeId → Bool
  | [], _ => true
  | cls :: cs, n :: vs =>
      (view.classOf (g.labelOf n) == cls) && typesOk g view cs vs
  | _ :: _, [] => false

/-- The SPARQL side's relationship check: every compiled triple holds
over the candidate (a flipped triple is the pattern reversed). -/
def relsOk (g : Graph) : List RelTriple → List NodeId → Bool
  | [], _ => true
  | ⟨p, flipped⟩ :: rs, n :: m :: rest =>
      (match flipped with
       | false => g.edgeOf p n m
       | true => g.edgeOf p m n) &&
        relsOk g rs (m :: rest)
  | _ :: _, _ => false

-- ── The translation (the engine's compile, as data) ────────────────────────

/-- The compiled type constraints: the start label's class, then each
hop target's class. -/
def typesFrom (view : View) (cur : Label) (hs : List Hop) : List Class :=
  view.classOf cur :: hs.map (fun h => view.classOf h.label)

/-- The compiled relationship triples: one per hop, the predicate
namespaced by the class of the node at the triple's subject. -/
def compileRels (view : View) : Label → List Hop → List RelTriple
  | _, [] => []
  | prev, h :: hs =>
      match h.dir with
      | .right =>
          RelTriple.mk (Pred.mk (view.classOf prev) h.rel) false ::
            compileRels view h.label hs
      | .left =>
          RelTriple.mk (Pred.mk (view.classOf h.label) h.rel) true ::
            compileRels view h.label hs

/-- The translation: the engine's `compile_view_query` shape — types
from the labels through the view, one triple per hop, and the filters,
returns and limit carried through unchanged (the engine's conventions). -/
def compile (q : Query) (view : View) : SparqlPlan :=
  { types := typesFrom view q.startLabel q.hops
    rels := compileRels view q.startLabel q.hops
    filters := q.filters
    returns := q.returns
    limit := q.limit }

-- ── The answer pipelines ───────────────────────────────────────────────────

def applyLimit (lim : Option Nat) (xs : List (List NodeId)) :
    List (List NodeId) :=
  match lim with
  | some n => xs.take n
  | none => xs

/-- The openCypher answer set: candidates satisfying the pattern and
the filters, projected, limited. -/
def cypherAnswers (q : Query) (view : View) (g : Graph) :
    List (List NodeId) :=
  applyLimit q.limit
    ((tuples (q.hops.length + 1) g.nodeIds).filter
      (fun vs =>
        pathOk g view q.hops q.startLabel vs && filtersOk g q.filters 0 vs)
      |> List.map (fun vs => project q.returns vs))

/-- The SPARQL answer set: the compiled plan's shapes over the same
candidate space, projected and limited identically. -/
def sparqlAnswers (p : SparqlPlan) (g : Graph) (view : View) :
    List (List NodeId) :=
  applyLimit p.limit
    ((tuples (p.rels.length + 1) g.nodeIds).filter
      (fun vs =>
        typesOk g view p.types vs && relsOk g p.rels vs &&
          filtersOk g p.filters 0 vs)
      |> List.map (fun vs => project p.returns vs))

-- ── The BEq bridges ────────────────────────────────────────────────────────

theorem labelBeq_iff (a b : Label) : ((a == b) = true) ↔ (a = b) :=
  ⟨fun hab => by
    cases a <;> cases b <;> simp_all (config := { decide := true }),
   fun hab => by
    rw [hab]
    cases b <;> rfl⟩

theorem classBeq_iff (a b : Class) : ((a == b) = true) ↔ (a = b) :=
  ⟨fun hab => by
    cases a <;> cases b <;> simp_all (config := { decide := true }),
   fun hab => by
    rw [hab]
    cases b <;> rfl⟩

/-- The label↔class bridge: a node's label equals a pattern label
exactly when the view maps the node's label to the view's class of
the pattern label. Forward: congruence. Backward: injectivity — the
theorem's stated condition. -/
theorem bridge (g : Graph) (view : View) (h : viewDistinguishes view)
    (n : NodeId) (l : Label) :
    (g.labelOf n == l) = (view.classOf (g.labelOf n) == view.classOf l) := by
  have hinj : ∀ l1 l2, view.classOf l1 = view.classOf l2 → l1 = l2 := h
  have h3 :
      (view.classOf (g.labelOf n) = view.classOf l) ↔ (g.labelOf n = l) :=
    ⟨fun heq => hinj _ _ heq, fun heq => congrArg view.classOf heq⟩
  have key :
      ((g.labelOf n == l) = true) ↔
        ((view.classOf (g.labelOf n) == view.classOf l) = true) :=
    Iff.trans (labelBeq_iff _ _)
      (Iff.trans h3.symm (classBeq_iff _ _).symm)
  cases hb : (g.labelOf n == l) <;>
    cases hc : (view.classOf (g.labelOf n) == view.classOf l) <;>
    simp_all (config := { decide := true })

-- ── The equivalence proof ──────────────────────────────────────────────────

/-- The compiled plan's rels are in bijection with the hops. -/
theorem compileRels_length (view : View) (prev : Label) :
    ∀ (hs : List Hop), (compileRels view prev hs).length = hs.length := by
  intro hs
  induction hs generalizing prev with
  | nil => rfl
  | cons h hps ih =>
      cases h with
      | mk dir rel tl =>
          cases dir <;> simp [compileRels, ih]

/-- The pointwise agreement: over every candidate tuple, the
openCypher pattern check holds exactly when the compiled plan's type
and relationship checks hold. Induction on the hops, generalizing the
current label and the candidate; the label↔class bridge is where the
view's injectivity enters, and the edge constraints agree by
construction (the compiled predicate is the same typed predicate). -/
theorem hop_agree (g : Graph) (view : View) (h : viewDistinguishes view) :
    ∀ (cur : Label) (hs : List Hop) (vs : List NodeId),
      pathOk g view hs cur vs =
        (typesOk g view (typesFrom view cur hs) vs &&
          relsOk g (compileRels view cur hs) vs) := by
  intro cur hs
  induction hs generalizing cur with
  | nil =>
      intro vs
      cases vs with
      | nil => simp [pathOk, typesOk, relsOk, typesFrom, compileRels]
      | cons n rest =>
          simp [pathOk, typesOk, relsOk, typesFrom, compileRels]
          rw [bridge g view h n cur]
  | cons hp hps ih =>
      intro vs
      cases vs with
      | nil =>
          have hL : pathOk g view (hp :: hps) cur [] = false := by
            simp [pathOk]
          have hT : typesOk g view (typesFrom view cur (hp :: hps)) [] = false := by
            simp [typesOk, typesFrom]
          rw [hL, hT, Bool.false_and]
      | cons n rest =>
          cases rest with
          | nil =>
              have hL : pathOk g view (hp :: hps) cur [n] = false := by
                simp only [pathOk]
                exact Bool.and_false _
              have hT :
                  typesOk g view (typesFrom view cur (hp :: hps)) [n] = false := by
                simp [typesOk, typesFrom, Bool.and_false]
              rw [hL, hT, Bool.false_and]
          | cons m rest' =>
              cases hp with
              | mk dir rel tl =>
                  cases dir with
                  | right =>
                      simp [pathOk, typesOk, relsOk, typesFrom, compileRels,
                        edgeOk]
                      rw [ih tl (m :: rest')]
                      simp [typesOk, typesFrom]
                      rw [bridge g view h n cur, bridge g view h m tl]
                      generalize
                        hA : (view.classOf (g.labelOf n) == view.classOf cur) = A
                      generalize
                        hB : (view.classOf (g.labelOf m) == view.classOf tl) = B
                      generalize
                        hE : (g.edgeOf (Pred.mk (view.classOf cur) rel) n m) = E
                      generalize
                        hT :
                          (typesOk g view
                            (List.map (fun h => view.classOf h.label) hps)
                              rest') = T
                      generalize
                        hR :
                          (relsOk g (compileRels view tl hps) (m :: rest')) = R
                      cases A <;> cases B <;> cases E <;> cases T <;> cases R <;>
                        rfl
                  | left =>
                      simp [pathOk, typesOk, relsOk, typesFrom, compileRels,
                        edgeOk]
                      rw [ih tl (m :: rest')]
                      simp [typesOk, typesFrom]
                      rw [bridge g view h n cur, bridge g view h m tl]
                      generalize
                        hA : (view.classOf (g.labelOf n) == view.classOf cur) = A
                      generalize
                        hB : (view.classOf (g.labelOf m) == view.classOf tl) = B
                      generalize
                        hE : (g.edgeOf (Pred.mk (view.classOf tl) rel) m n) = E
                      generalize
                        hT :
                          (typesOk g view
                            (List.map (fun h => view.classOf h.label) hps)
                              rest') = T
                      generalize
                        hR :
                          (relsOk g (compileRels view tl hps) (m :: rest')) = R
                      cases A <;> cases B <;> cases E <;> cases T <;> cases R <;>
                        rfl

/-- `fq/translation_equivalence`: translating a query between the
supported query languages and executing the translation returns the
same answer set as executing the original. The view's injectivity is
the theorem's stated condition (the engine's `GraphView.validate` does
not enforce it). -/
theorem translation_equivalence (q : Query) (view : View) (g : Graph)
    (h : viewDistinguishes view) :
    sparqlAnswers (compile q view) g view = cypherAnswers q view g := by
  simp only [cypherAnswers, sparqlAnswers, compile]
  rw [compileRels_length view q.startLabel q.hops]
  refine congrArg (applyLimit q.limit) ?_
  refine congrArg (List.map (project q.returns)) ?_
  refine List.filter_congr ?_
  intro vs _
  rw [hop_agree g view h q.startLabel q.hops vs]

-- ── The planted translation errors (the refusal battery) ───────────────────

/-- Planted error: the compiled triples keep the wrong orientation —
every relationship triple is checked against the reversed edge. -/
def compilePlantedFlip (q : Query) (view : View) : SparqlPlan :=
  let p := compile q view
  { p with rels := p.rels.map (fun r => ⟨r.p, !r.flipped⟩) }

/-- The class flip of the wrong-class plant. -/
def flipClass : Class → Class
  | .cls0 => .cls1
  | .cls1 => .cls0
  | .cls2 => .cls2

/-- Planted error: the compiled triples carry the wrong class — the
predicate's class component is flipped between cls0 and cls1. -/
def compilePlantedWrongClass (q : Query) (view : View) : SparqlPlan :=
  let p := compile q view
  { p with
    rels :=
      p.rels.map (fun r => ⟨Pred.mk (flipClass r.p.cls) r.p.rel, r.flipped⟩) }

/-- Planted error: the compiled plan drops the first return position
(the projection is wrong). -/
def compilePlantedBadProjection (q : Query) (view : View) : SparqlPlan :=
  let p := compile q view
  { p with returns := q.returns.drop 1 }

-- ── The witnesses ──────────────────────────────────────────────────────────

/-- The witness view: the labels' classes, distinguished. -/
def witnessView : View :=
  { classOf := fun l =>
      match l with
      | .person => .cls0
      | .org => .cls1
      | .place => .cls2 }

/-- The witness graph: person(0) —r1→ org(1), person(0) —r2→
place(2), no other edges; node 3 is an isolated person. -/
def witnessGraph : Graph :=
  { nodeIds := [0, 1]
    labelOf := fun n =>
      match n with
      | 0 => .person
      | _ => .org
    propOf := fun _ _ => none
    edgeOf := fun p a b =>
      match p, a, b with
      | ⟨.cls0, .r0⟩, 0, 1 => true
      | _, _, _ => false }

/-- The witness query: `(a:person)-[:r0]->(b:org)`, both positions
returned. -/
def witnessQuery : Query :=
  { startLabel := .person
    hops := [⟨.right, .r0, .org⟩]
    filters := []
    returns := [0, 1]
    limit := none }

/-- The two-hop example: org ←r1— person —r2→ place with a WHERE
comparison on the person's age and a limit. -/
def exampleQuery2 : Query :=
  { startLabel := .org
    hops := [⟨.left, .r1, .person⟩, ⟨.right, .r2, .place⟩]
    filters := [{ pos := 1, prop := "age", op := .lt, val := .nat 30 }]
    returns := [1, 2]
    limit := some 1 }

/-- The two-hop example's graph: person(0, age 25), org(1, age 40),
place(2), person(3); person(0) —r1→ org(1), person(0) —r2→ place(2). -/
def exampleGraph2 : Graph :=
  { nodeIds := [0, 1, 2, 3]
    labelOf := fun n =>
      match n with
      | 1 => .org
      | 2 => .place
      | _ => .person
    propOf := fun n p =>
      if n == 0 then
        if p == "age" then some (.nat 25) else none
      else if n == 1 then
        if p == "age" then some (.nat 40) else none
      else
        none
    edgeOf := fun p a b =>
      match p, a, b with
      | ⟨.cls0, .r1⟩, 0, 1 => true
      | ⟨.cls0, .r2⟩, 0, 2 => true
      | _, _, _ => false }

theorem witness_view_distinguishes : viewDistinguishes witnessView := by
  intro l1 l2 heq
  cases l1 <;> cases l2 <;> simp_all (config := { decide := true })

/-- The engine's translation on the witness query preserves the answer
set (a closed instance of the theorem, checked by computation). -/
theorem witness_engine_agrees :
    sparqlAnswers (compile witnessQuery witnessView) witnessGraph witnessView =
      cypherAnswers witnessQuery witnessView witnessGraph := by
  decide

/-- Refusal: the flipped-orientation plant changes the witness query's
answer set, so the model's checker refuses it. -/
theorem witness_planted_flip_refused :
    sparqlAnswers (compilePlantedFlip witnessQuery witnessView) witnessGraph
        witnessView ≠
      cypherAnswers witnessQuery witnessView witnessGraph := by
  decide

/-- Refusal: the wrong-class plant changes the witness query's answer
set, so the model's checker refuses it. -/
theorem witness_planted_wrong_class_refused :
    sparqlAnswers (compilePlantedWrongClass witnessQuery witnessView)
        witnessGraph witnessView ≠
      cypherAnswers witnessQuery witnessView witnessGraph := by
  decide

/-- Refusal: the wrong-projection plant changes the witness query's
answer set, so the model's checker refuses it. -/
theorem witness_planted_bad_projection_refused :
    sparqlAnswers (compilePlantedBadProjection witnessQuery witnessView)
        witnessGraph witnessView ≠
      cypherAnswers witnessQuery witnessView witnessGraph := by
  decide

end QueryTranslation
