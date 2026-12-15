/-
MEDULLA-FEDERATED-QUERY-R757.6 — the shape-validation model.

`fq/shacl_shex_validation_semantics`: the SHACL and ShEx validators
report exactly the violations the standards define — no violation is
invented and no declared violation is missed.

What is modelled (scope stated in the row text and the plan's dated
amendment, 2026-12-15): the report semantics of the two engines —
`crates/medulla-shacl/src/validate.rs` (`validate` →
`ValidationReport { conforms, results }`) and
`crates/medulla-shex/src/validate.rs` (`validate` → `ShexReport {
conforms, results }`), whose wire projections are
`ShaclValidationReport` / `ShexValidationReport` of
`crates/medulla-query-types/src/rdf_report.rs`. The constraint
vocabularies are referenced as data: the SHACL constraint-component
IRIs of `crates/medulla-shacl/src/vocab.rs` and the ShEx triple-
constraint / closed-shape vocabulary of
`crates/medulla-shex/src/schema.rs`.

Model shape, per validator — two definitions and one proof:

* the engine pipeline, as data: the engine's own traversal (root
  shapes → focus nodes → value nodes → per-component checks → result
  accumulation; per shape-map entry → matcher → per-entry verdict),
  written exactly as `validate.rs` runs it;
* the declared semantics, as data: what the standard defines — the
  SHACL Core component conditions (SHACL Core §3) over the shape's
  value nodes, the ShEx per-arc bounds and closed-shape conditions —
  as an independent comprehension;
* the theorem: the two outputs are EQUAL — the engine reports exactly
  the declared violations (no invented, no missed), and each report's
  `conforms` is derived from them exactly as the engines derive it
  (`ValidationReport::from_results`: no results at any severity;
  `ShexReport::from_results`: every entry conforms).

The SHACL fragment: the four SHACL Core components the engine checks
over the value nodes — `sh:minCount` / `sh:maxCount` (set-level),
`sh:hasValue` (set-level) and `sh:in` (per value node, one violation
per offending value) — over `sh:targetNode` targets and predicate
paths. The component order (min, max, hasValue, in) is the engine's
evaluation order in the fragment. `sh:sparql` (which aborts the run by
design rather than reporting), the target classes, the logical and
node-kind components and `sh:closed` are out of scope, stated and
never silent.

The ShEx fragment: a shape is its closed flag, its `extra` predicate
list and a list of triple constraints (the engine's `EachOf`
conjunction: every constraint must match); each constraint is
predicate + optional value set + `[min, max]` bounds (engine
`max == -1` unbounded). The closed-shape condition — every arc's
predicate mentioned or listed in `extra` — is checked ONLY for a
closed shape, on both sides: the engine's `match_shape` gates it on
`shape.closed`, and the ShEx standard defines closedness the same way
(an open shape accepts unmentioned arcs). OneOf alternation, shape
references and combinator nesting are out of scope (with the
shared-predicate partition, MEDULLA-133). The exactness theorem
carries the fragment's condition explicitly: the shape mentions each
predicate at most once (`predicatesDistinct`) — the condition under
which the engine's documented common-case greedy partition IS the
standard's semantics (the crate's own bound); under shared predicates
the engine's greedy consumption may differ, which is the recorded
MEDULLA-133 follow-up.

The planted battery: a report with an INVENTED violation (a result no
declared component defines), a report that MISSES a declared violation,
and a report whose `conforms` disagrees with its own results — the
checkers (`checkShaclCase` / `checkShexCase`) refuse all of them, and
the bound test drives the refusal with FORMAL_CHECK_FAILED.

Terms are the model's finite domains (`Node`, `Pred`) standing for the
engine's N-Triples lexical forms — the exactness is over the violation
identity (focus, shape, component, value), not the lexical encoding;
the same finite-domain discipline as the rewrite model's `Key` domain.

Filename deviation (recorded): the row's planned file name
`formal/models/shape-validation.lean` — a hyphen is not a valid Lean
module name, so the module is `shape_validation`.
-/

namespace ShapeValidation

-- ── Shared data: terms, triples, arcs ───────────────────────────────────────

/-- A term of the model's finite domain (the engine's reports carry the
N-Triples lexical form; the exactness is over the violation identity). -/
inductive Node where
  | n0
  | n1
  | n2
  | n3
  deriving DecidableEq, BEq, Repr

/-- A predicate of the model's finite domain. -/
inductive Pred where
  | p0
  | p1
  | p2
  deriving DecidableEq, BEq, Repr

/-- One ground triple of the data graph (subject, predicate, object). -/
structure Triple where
  subject : Node
  predicate : Pred
  object : Node
  deriving DecidableEq, BEq, Repr

/-- A focus node's outgoing arc — the engine's `Arc`
(`crates/medulla-shex/src/validate.rs`). -/
structure Arc where
  predicate : Pred
  object : Node
  deriving DecidableEq, BEq, Repr

/-- The objects of predicate `p` at node `s`, in graph order. -/
def objectsOf (g : List Triple) (s : Node) (p : Pred) : List Node :=
  (g.filter (fun t => t.subject == s && t.predicate == p)).map (fun t => t.object)

/-- The outgoing arcs of a node, in graph order. -/
def outgoingArcs (g : List Triple) (n : Node) : List Arc :=
  (g.filter (fun t => t.subject == n)).map
    (fun t => { predicate := t.predicate, object := t.object })

-- ── The SHACL fragment ──────────────────────────────────────────────────────

/-- A SHACL shape — the fragment's parse of the engine's `Shape`
(`crates/medulla-shacl/src/shapes.rs`): the `sh:targetNode` target (the
engine selects it as the focus node), the optional `sh:path` (none ⇒ node
shape, the value is the focus itself; some p ⇒ property shape, the values
are the objects of p), and the four fragment components. -/
structure ShaclShape where
  shape : Node
  focus : Node
  path : Option Pred
  minCount : Option Nat
  maxCount : Option Nat
  hasValue : Option Node
  allowed : Option (List Node)
  deriving DecidableEq, BEq, Repr

/-- The shape's value nodes (SHACL Core §3: a node shape's value is the
focus itself; a property shape's values are its path's objects). -/
def shaclValues (s : ShaclShape) (g : List Triple) : List Node :=
  match s.path with
  | none => [s.focus]
  | some p => objectsOf g s.focus p

/-- The constraint-component IRIs the engine reports
(`crates/medulla-shacl/src/vocab.rs`), as data. -/
def ccMinCount : String := "http://www.w3.org/ns/shacl#MinCountConstraintComponent"
def ccMaxCount : String := "http://www.w3.org/ns/shacl#MaxCountConstraintComponent"
def ccHasValue : String := "http://www.w3.org/ns/shacl#HasValueConstraintComponent"
def ccIn : String := "http://www.w3.org/ns/shacl#InConstraintComponent"

/-- The standard's component conditions (SHACL Core), as the semantics
the declared comprehension consumes: `sh:minCount` fails set-level when
the value count is below the bound (`validate.rs`: `values.len() < *n`);
`sh:maxCount` fails set-level when above; `sh:hasValue` fails set-level
when the value is absent; `sh:in` fails PER VALUE NODE, so its declared
violations carry one offending value each. -/
def minCountFails (s : ShaclShape) (g : List Triple) : Bool :=
  match s.minCount with
  | none => false
  | some n => (shaclValues s g).length < n

def maxCountFails (s : ShaclShape) (g : List Triple) : Bool :=
  match s.maxCount with
  | none => false
  | some n => n < (shaclValues s g).length

def hasValueFails (s : ShaclShape) (g : List Triple) : Bool :=
  match s.hasValue with
  | none => false
  | some v => !((shaclValues s g).contains v)

def inOffenders (s : ShaclShape) (g : List Triple) : List Node :=
  match s.allowed with
  | none => []
  | some allowed => (shaclValues s g).filter (fun x => !allowed.contains x)

/-- One `sh:ValidationResult` of the fragment: the focus node, the source
shape, the constraint component, and `sh:value` when the component reports
one. (`sh:resultPath`, `sh:resultMessage` and `sh:resultSeverity` are wire
details the engine carries verbatim; the fragment's exactness is over the
violation identity.) -/
structure ShaclViolation where
  focus : Node
  shape : Node
  component : String
  value : Option Node
  deriving DecidableEq, BEq, Repr

def setViolation (s : ShaclShape) (iri : String) : ShaclViolation :=
  { focus := s.focus, shape := s.shape, component := iri, value := none }

def valueViolation (s : ShaclShape) (iri : String) (x : Node) : ShaclViolation :=
  { focus := s.focus, shape := s.shape, component := iri, value := some x }

/-- One row of the fragment's component table: the component's IRI, its
set-level failing condition, and the offending values of a per-value
component (empty for a set-level component). -/
structure ComponentCheck where
  iri : String
  fails : Bool
  offenders : List Node

/-- The declared side — what the standard DEFINES: the shape's component
table (the four fragment components, in the engine's evaluation order),
comprehended over the failing conditions. -/
def shaclComponents (s : ShaclShape) (g : List Triple) : List ComponentCheck :=
  [ { iri := ccMinCount, fails := minCountFails s g, offenders := [] }
  , { iri := ccMaxCount, fails := maxCountFails s g, offenders := [] }
  , { iri := ccHasValue, fails := hasValueFails s g, offenders := [] }
  , { iri := ccIn, fails := false, offenders := inOffenders s g } ]

def declaredShapeViolations (s : ShaclShape) (g : List Triple) : List ShaclViolation :=
  (shaclComponents s g).flatMap
    fun c => if c.fails then [setViolation s c.iri]
              else c.offenders.map (fun x => valueViolation s c.iri x)

def declaredShaclViolations (shapes : List ShaclShape) (g : List Triple) :
    List ShaclViolation :=
  shapes.flatMap (fun s => declaredShapeViolations s g)

/-- The engine pipeline, as data: the engine's traversal of `validate` —
over the root shapes in graph order, per shape the value nodes, the
set-level component checks in evaluation order, then the per-value
component's offending values. -/
def shaclShapeResults (s : ShaclShape) (g : List Triple) : List ShaclViolation :=
  (if minCountFails s g then [setViolation s ccMinCount] else []) ++
    ((if maxCountFails s g then [setViolation s ccMaxCount] else []) ++
      ((if hasValueFails s g then [setViolation s ccHasValue] else []) ++
        (inOffenders s g).map (fun x => valueViolation s ccIn x)))

def shaclEngineResults : List ShaclShape → List Triple → List ShaclViolation
  | [], _ => []
  | s :: rest, g => shaclShapeResults s g ++ shaclEngineResults rest g

/-- The engine's `ValidationReport` (`crates/medulla-shacl/src/report.rs`):
`conforms` is derived from the results — `ValidationReport::from_results`:
true iff there is no result of ANY severity (the normative W3C definition
the engine's doc states). -/
structure ShaclReport where
  conforms : Bool
  results : List ShaclViolation

def shaclEngineReport (shapes : List ShaclShape) (g : List Triple) : ShaclReport :=
  let results := shaclEngineResults shapes g
  { conforms := results.isEmpty, results := results }

-- ── The SHACL exactness theorems ────────────────────────────────────────────

theorem shacl_shape_results_exact :
    ∀ (s : ShaclShape) (g : List Triple),
      shaclShapeResults s g = declaredShapeViolations s g := by
  intro s g
  simp only [shaclShapeResults, declaredShapeViolations, shaclComponents]
  generalize hb1 : minCountFails s g = b1
  generalize hb2 : maxCountFails s g = b2
  generalize hb3 : hasValueFails s g = b3
  generalize ho : inOffenders s g = os
  cases b1 <;> cases b2 <;> cases b3 <;>
    simp [List.append_nil]

theorem shacl_reports_exactly_declared :
    ∀ (shapes : List ShaclShape) (g : List Triple),
      shaclEngineResults shapes g = declaredShaclViolations shapes g := by
  intro shapes
  induction shapes with
  | nil => intro g; rfl
  | cons s rest ih =>
    intro g
    show shaclShapeResults s g ++ shaclEngineResults rest g =
      declaredShapeViolations s g ++ declaredShaclViolations rest g
    rw [shacl_shape_results_exact s g, ih g]

theorem shacl_report_conforms_derived :
    ∀ (shapes : List ShaclShape) (g : List Triple),
      (shaclEngineReport shapes g).conforms =
        (declaredShaclViolations shapes g).isEmpty := by
  intro shapes g
  show (shaclEngineResults shapes g).isEmpty =
    (declaredShaclViolations shapes g).isEmpty
  rw [shacl_reports_exactly_declared]

-- ── The ShEx fragment ───────────────────────────────────────────────────────

/-- One ShEx triple constraint (`crates/medulla-shex/src/schema.rs`:
`TripleConstraint` with `min`/`max`, engine `max == -1` unbounded) —
predicate, optional value set, `[min, max]` bounds. -/
structure TripleConstraint where
  predicate : Pred
  values : Option (List Node)
  min : Nat
  max : Option Nat
  deriving DecidableEq, BEq, Repr

/-- A ShEx shape — the engine's `Shape` (`closed`, `extra`, and its
triple expression in the fragment's `EachOf`-of-constraints form: every
constraint must match). OneOf alternation, shape references and
combinator nesting are out of scope, stated above. -/
structure ShExShape where
  closed : Bool
  extra : List Pred
  constraints : List TripleConstraint
  deriving DecidableEq, BEq, Repr

/-- The shape mentions each predicate at most once — the fragment's
condition, the condition under which the engine's documented common-case
greedy partition IS the standard's semantics. -/
def predicatesDistinct (cs : List TripleConstraint) : Prop :=
  List.Nodup (cs.map (fun c => c.predicate))

/-- Does an object satisfy a constraint's value set? (`none` = any value.) -/
def objectInValues (values : Option (List Node)) (o : Node) : Bool :=
  match values with
  | none => true
  | some vs => vs.contains o

/-- Consumed-membership — the engine's consumed-set test, in decided
structural-equality form (the relation `List.contains` computes; kept
decided so the proofs carry no BEq-lawfulness detour). -/
def isConsumed (consumed : List Arc) (a : Arc) : Bool :=
  consumed.any (fun x => decide (a = x))

/-- An arc is eligible for a constraint when its predicate matches, its
object satisfies the value set, and (the engine's greedy partition) the
arc is not already consumed by an earlier constraint. -/
def eligibleArcs (arcs : List Arc) (c : TripleConstraint) (consumed : List Arc) :
    List Arc :=
  arcs.filter
    (fun a => a.predicate == c.predicate && objectInValues c.values a.object &&
      !isConsumed consumed a)

/-- The arcs eligible for a constraint ignoring consumption — the standard's
per-arc count is over these. -/
def eligibleAll (arcs : List Arc) (c : TripleConstraint) : List Arc :=
  arcs.filter (fun a => a.predicate == c.predicate && objectInValues c.values a.object)

/-- The bounds a count must satisfy: at least `min`, at most `max` when
bounded (the engine's `take_within_bounds`: `count < min` or
`max != -1 && count > max` refuses). -/
def boundsOk (c : TripleConstraint) (n : Nat) : Bool :=
  decide (c.min <= n) &&
    (match c.max with
     | none => true
     | some m => decide (n <= m))

def countOk (c : TripleConstraint) (arcs : List Arc) : Bool :=
  boundsOk c ((eligibleAll arcs c).length)

/-- The engine's matcher, as data: `match_triple_expr` over the
`EachOf`-of-constraints form — per constraint, the conforming (eligible,
unconsumed) arcs' count against the bounds, the matched arcs consumed on
success, the whole conjunction failing at the first breach. The returned
pair is (matched, consumed) exactly as `match_shape` carries the consumed
set into the closed-shape check. -/
def shexMatch (arcs : List Arc) (cs : List TripleConstraint) (consumed : List Arc) :
    Bool × List Arc :=
  match cs with
  | [] => (true, consumed)
  | c :: rest =>
    let elig := eligibleArcs arcs c consumed
    if boundsOk c elig.length then
      let (ok, consumed') := shexMatch arcs rest (consumed ++ elig)
      (ok, consumed')
    else
      (false, consumed)

/-- The union of the constraints' eligible arcs — what a successful
matching consumes, predicate by predicate. -/
def eligibleUnion (cs : List TripleConstraint) (arcs : List Arc) : List Arc :=
  cs.flatMap (fun c => eligibleAll arcs c)

def anyEligible (cs : List TripleConstraint) (a : Arc) : Bool :=
  cs.any (fun c => a.predicate == c.predicate && objectInValues c.values a.object)

/-- The engine's per-entry verdict: the matcher's conjunction, and —
ONLY for a closed shape (`match_shape` gates the check on
`shape.closed`) — the closed-shape check over the MATCHED run: the
engine rejects every unconsumed arc whose predicate is not in
`extra`. An open shape accepts unmentioned arcs. -/
def shexEngineVerdict (shape : ShExShape) (g : List Triple) (n : Node) : Bool :=
  let arcs := outgoingArcs g n
  let m := shexMatch arcs shape.constraints []
  m.1 &&
    (!shape.closed ||
      arcs.all (fun a => isConsumed m.2 a || shape.extra.contains a.predicate))

/-- The declared side — what the standard defines per entry: every
constraint's eligible-arc count within its bounds, and — ONLY for a
closed shape, exactly as the engine's `match_shape` gates it — every
arc's predicate mentioned or listed in `extra`. An open shape accepts
unmentioned arcs. -/
def shexStdVerdict (shape : ShExShape) (g : List Triple) (n : Node) : Bool :=
  let arcs := outgoingArcs g n
  (shape.constraints.all (fun c => countOk c arcs)) &&
    (!shape.closed ||
      (arcs.all
        (fun a => shape.extra.contains a.predicate || anyEligible shape.constraints a)))

/-- One shape-map entry: a focus node tested against one shape label. -/
structure ShExEntry where
  node : Node
  shape : String
  deriving DecidableEq, BEq, Repr

/-- One result-shape-map entry — the engine's `NodeResult`
(`crates/medulla-shex/src/report.rs`): the outcome of testing one focus
node against one shape label. -/
structure ShExNodeResult where
  node : Node
  shape : String
  conforms : Bool
  deriving DecidableEq, BEq, Repr

/-- The engine's `ShexReport` (`crates/medulla-shex/src/report.rs`): one
result per shape-map entry, in input order; `conforms` derived —
`ShexReport::from_results`: true iff every result conforms. -/
structure ShExReport where
  conforms : Bool
  results : List ShExNodeResult

def shexEngineReport (shape : ShExShape) (g : List Triple) (entries : List ShExEntry) :
    ShExReport :=
  let results := entries.map
    fun e => ({ node := e.node, shape := e.shape,
                conforms := shexEngineVerdict shape g e.node } : ShExNodeResult)
  { conforms := results.all ShExNodeResult.conforms, results := results }

def shexDeclaredVerdicts (shape : ShExShape) (g : List Triple)
    (entries : List ShExEntry) : List Bool :=
  entries.map (fun e => shexStdVerdict shape g e.node)

-- ── ShEx proof helpers ──────────────────────────────────────────────────────

theorem pred_eq_of_beq {a b : Pred} (h : (a == b) = true) : a = b := by
  cases a <;> cases b <;> first | rfl | (exfalso; revert h; decide)

theorem bool_or_comm (a b : Bool) : (a || b) = (b || a) := by
  cases a <;> cases b <;> rfl

theorem all_cons_eq {α : Type} (p : α → Bool) (a : α) (as : List α) :
    (a :: as).all p = (p a && as.all p) := rfl

theorem filter_eq_pointwise {α : Type} (p q : α → Bool) (h : ∀ a, p a = q a)
    (l : List α) : l.filter p = l.filter q := by
  induction l with
  | nil => rfl
  | cons a as ih => rw [List.filter_cons, List.filter_cons, h a, ih]

theorem all_eq_pointwise {α : Type} (p q : α → Bool) (l : List α)
    (h : ∀ a ∈ l, p a = q a) : l.all p = l.all q := by
  induction l with
  | nil => rfl
  | cons a as ih =>
    rw [all_cons_eq, all_cons_eq, h a (List.mem_cons.mpr (Or.inl rfl)),
      ih (fun b hb => h b (List.mem_cons.mpr (Or.inr hb)))]

theorem map_congr {α β : Type} (f g : α → β) (h : ∀ x, f x = g x) (l : List α) :
    l.map f = l.map g := by
  induction l with
  | nil => rfl
  | cons a as ih => simp [h a, ih]

theorem all_congr {α : Type} (f g : α → Bool) (h : ∀ x, f x = g x) (l : List α) :
    l.all f = l.all g := by
  induction l with
  | nil => rfl
  | cons a as ih => simp [h a, ih]

theorem all_map (p : Bool → Bool) {α : Type} (f : α → Bool) (l : List α) :
    (l.map f).all p = l.all (fun x => p (f x)) := by
  induction l with
  | nil => rfl
  | cons a as ih => simp only [List.map_cons, all_cons_eq, ih]

theorem shexEngineVerdict_eq (shape : ShExShape) (g : List Triple) (n : Node) :
    shexEngineVerdict shape g n =
      ((shexMatch (outgoingArcs g n) shape.constraints []).1 &&
        (!shape.closed ||
          (outgoingArcs g n).all
            (fun a =>
              isConsumed (shexMatch (outgoingArcs g n) shape.constraints []).2 a ||
                shape.extra.contains a.predicate))) := rfl

theorem shexStdVerdict_eq (shape : ShExShape) (g : List Triple) (n : Node) :
    shexStdVerdict shape g n =
      ((shape.constraints.all (fun c => countOk c (outgoingArcs g n))) &&
        (!shape.closed ||
          ((outgoingArcs g n).all
            (fun a =>
              shape.extra.contains a.predicate || anyEligible shape.constraints a)))) := rfl

theorem shexMatch_cons (arcs : List Arc) (c0 : TripleConstraint)
    (rest : List TripleConstraint) (consumed : List Arc) :
    shexMatch arcs (c0 :: rest) consumed =
      if boundsOk c0 (eligibleArcs arcs c0 consumed).length
        then shexMatch arcs rest (consumed ++ eligibleArcs arcs c0 consumed)
        else (false, consumed) := by
  rfl

/-- Under the fragment's condition, consumption never hides an eligible
arc: every consumed arc sits on a predicate the constraint does not
mention, so filtering the unconsumed arcs equals filtering all arcs. -/
theorem eligibleArcs_neutral :
    ∀ (cs : List TripleConstraint) (arcs : List Arc) (consumed : List Arc),
      predicatesDistinct cs →
      (∀ x ∈ consumed, ∀ c ∈ cs, x.predicate ≠ c.predicate) →
      ∀ (c : TripleConstraint) (_ : c ∈ cs),
        eligibleArcs arcs c consumed = eligibleAll arcs c := by
  intro cs arcs consumed _ hdisj c hc
  have hpoint :
      ∀ a : Arc,
        (a.predicate == c.predicate && objectInValues c.values a.object &&
          !isConsumed consumed a) =
          (a.predicate == c.predicate && objectInValues c.values a.object) := by
    intro a
    by_cases hpc : (a.predicate == c.predicate) = true
    · have hne : (!isConsumed consumed a) = true := by
        by_cases hic : (isConsumed consumed a) = true
        · exfalso
          have hex : ∃ x, x ∈ consumed ∧ decide (a = x) = true :=
            List.any_eq_true.mp hic
          rcases hex with ⟨x, hxmem, hdec⟩
          have hx : a = x := of_decide_eq_true hdec
          have hne' := hdisj x hxmem c hc
          exact hne' (by rw [← hx]; exact pred_eq_of_beq hpc)
        · have hbf : isConsumed consumed a = false := Bool.eq_false_iff.mpr hic
          rw [hbf]
          rfl
      rw [hpc, hne]
      simp
    · have hfalse : (a.predicate == c.predicate) = false := Bool.eq_false_iff.mpr hpc
      rw [hfalse]
      simp
  simp only [eligibleArcs, eligibleAll]
  exact filter_eq_pointwise _ _ hpoint arcs

/-- The consumed arcs of a successful prefix run all sit on the prefix's
predicates, which the tail does not mention — the disjointness the
inductions carry. -/
theorem disjoint_append_eligible (arcs : List Arc)
    (consumed : List Arc) (c0 : TripleConstraint) (rest : List TripleConstraint)
    (hnod : predicatesDistinct (c0 :: rest))
    (hdisj : ∀ x ∈ consumed, ∀ c ∈ c0 :: rest, x.predicate ≠ c.predicate) :
    ∀ x ∈ consumed ++ eligibleAll arcs c0, ∀ c2 ∈ rest, x.predicate ≠ c2.predicate := by
  intro x hxmem c2 hc2
  rcases List.mem_append.mp hxmem with hx | hx
  · exact hdisj x hx c2 (List.mem_cons.mpr (Or.inr hc2))
  · have hxFilter := List.mem_filter.mp hx
    have hband : (x.predicate == c0.predicate && objectInValues c0.values x.object) = true :=
      hxFilter.2
    have hpc : (x.predicate == c0.predicate) = true :=
      (Bool.and_eq_true_iff.mp hband).1
    have hnotin : c0.predicate ∉ rest.map (fun c => c.predicate) :=
      (List.nodup_cons.mp hnod).1
    intro hxc2
    exact hnotin (List.mem_map.mpr ⟨c2, hc2, hxc2.symm.trans (pred_eq_of_beq hpc)⟩)

theorem shex_match_ok_eq :
    ∀ (cs : List TripleConstraint) (arcs : List Arc) (consumed : List Arc),
      predicatesDistinct cs →
      (∀ x ∈ consumed, ∀ c ∈ cs, x.predicate ≠ c.predicate) →
      (shexMatch arcs cs consumed).1 =
        cs.all (fun c => boundsOk c (eligibleAll arcs c).length) := by
  intro cs
  induction cs with
  | nil => intro arcs consumed _ _; rfl
  | cons c0 rest ih =>
    intro arcs consumed hnod hdisj
    have helig : eligibleArcs arcs c0 consumed = eligibleAll arcs c0 :=
      eligibleArcs_neutral (c0 :: rest) arcs consumed hnod hdisj c0
        (List.mem_cons.mpr (Or.inl rfl))
    have hdisjPlus : ∀ x ∈ consumed ++ eligibleAll arcs c0, ∀ c2 ∈ rest,
        x.predicate ≠ c2.predicate :=
      disjoint_append_eligible arcs consumed c0 rest hnod hdisj
    rw [shexMatch_cons]
    cases hb : boundsOk c0 (eligibleArcs arcs c0 consumed).length
    · -- the first constraint breaches its bounds: the conjunction is false
      have hbc : boundsOk c0 (eligibleAll arcs c0).length = false := by
        rw [← helig]
        exact hb
      simp [hbc]
    · -- the first constraint holds: the recursion carries the tail
      have hbc : boundsOk c0 (eligibleAll arcs c0).length = true := by
        rw [← helig]
        exact hb
      have hgoal := ih arcs (consumed ++ eligibleAll arcs c0)
        ((List.nodup_cons.mp
          (show List.Nodup (c0.predicate :: rest.map (fun c => c.predicate)) from hnod)).2)
        hdisjPlus
      simp [helig, hbc]
      exact hgoal

theorem shex_match_consumed_exact :
    ∀ (cs : List TripleConstraint) (arcs consumed : List Arc),
      predicatesDistinct cs →
      (∀ x ∈ consumed, ∀ c ∈ cs, x.predicate ≠ c.predicate) →
      (shexMatch arcs cs consumed).1 = true →
      (shexMatch arcs cs consumed).2 = consumed ++ eligibleUnion cs arcs := by
  intro cs
  induction cs with
  | nil =>
    intro arcs consumed _ _ _
    simp [shexMatch, eligibleUnion]
  | cons c0 rest ih =>
    intro arcs consumed hnod hdisj hok
    have helig : eligibleArcs arcs c0 consumed = eligibleAll arcs c0 :=
      eligibleArcs_neutral (c0 :: rest) arcs consumed hnod hdisj c0
        (List.mem_cons.mpr (Or.inl rfl))
    have hdisjPlus : ∀ x ∈ consumed ++ eligibleAll arcs c0, ∀ c2 ∈ rest,
        x.predicate ≠ c2.predicate :=
      disjoint_append_eligible arcs consumed c0 rest hnod hdisj
    cases hb : boundsOk c0 (eligibleArcs arcs c0 consumed).length
    · -- the first constraint breaches: the run reports failure, so the ok
      -- hypothesis is contradictory — the branch is unreachable
      rw [shexMatch_cons] at hok
      rw [hb] at hok
      simp at hok
    · -- the first constraint holds: hok's run reduces to the tail's run
      rw [shexMatch_cons] at hok
      rw [hb] at hok
      simp at hok
      have hob : (shexMatch arcs rest (consumed ++ eligibleAll arcs c0)).1 = true := by
        rwa [helig] at hok
      have hrec := ih arcs (consumed ++ eligibleAll arcs c0)
        ((List.nodup_cons.mp
          (show List.Nodup (c0.predicate :: rest.map (fun c => c.predicate)) from hnod)).2)
        hdisjPlus hob
      rw [shexMatch_cons]
      simp [hb]
      rw [helig]
      rw [hrec]
      show (consumed ++ eligibleAll arcs c0) ++ eligibleUnion rest arcs =
        consumed ++ (eligibleAll arcs c0 ++ eligibleUnion rest arcs)
      rw [List.append_assoc]

/-- On arcs of the graph, consumption of the successful run's union is
exactly eligibility: the engine's closed-shape test and the standard's
"mentioned or listed in extra" test decide the same per arc. -/
theorem isConsumed_union_eq_anyEligible (cs : List TripleConstraint) (arcs : List Arc)
    (a : Arc) (ha : a ∈ arcs) :
    isConsumed (eligibleUnion cs arcs) a = anyEligible cs a := by
  cases hb : isConsumed (eligibleUnion cs arcs) a <;>
    cases ha2 : anyEligible cs a
  · rfl
  · -- isConsumed false but anyEligible true: an eligible arc would have to
    -- sit in the consumed union — contradiction
    exfalso
    have hex : ∃ c, c ∈ cs ∧
        (a.predicate == c.predicate && objectInValues c.values a.object) = true :=
      List.any_eq_true.mp ha2
    rcases hex with ⟨c, hcmem, hc⟩
    have hcIn : a ∈ eligibleAll arcs c := List.mem_filter.mpr ⟨ha, hc⟩
    have haU : a ∈ eligibleUnion cs arcs := List.mem_flatMap.mpr ⟨c, hcmem, hcIn⟩
    have hb' : isConsumed (eligibleUnion cs arcs) a = true :=
      List.any_eq_true.mpr ⟨a, haU, of_decide_eq_self_eq_true a⟩
    rw [hb] at hb'
    simp at hb'
  · -- isConsumed true but anyEligible false: the consumed arc is nowhere
    -- eligible — contradiction
    exfalso
    have hex : ∃ x, x ∈ eligibleUnion cs arcs ∧ decide (a = x) = true :=
      List.any_eq_true.mp hb
    rcases hex with ⟨x, hxmem, hdec⟩
    have hx : a = x := of_decide_eq_true hdec
    have haU : a ∈ eligibleUnion cs arcs := by rw [hx]; exact hxmem
    have hex2 : ∃ c, c ∈ cs ∧ a ∈ eligibleAll arcs c := List.mem_flatMap.mp haU
    rcases hex2 with ⟨c, hcmem, hcIn⟩
    have hcFilter := List.mem_filter.mp hcIn
    have hany : anyEligible cs a = true := List.any_eq_true.mpr ⟨c, hcmem, hcFilter.2⟩
    rw [ha2] at hany
    simp at hany
  · rfl

theorem shex_verdicts_are_exact :
    ∀ (shape : ShExShape) (g : List Triple) (n : Node),
      predicatesDistinct shape.constraints →
      shexEngineVerdict shape g n = shexStdVerdict shape g n := by
  intro shape g n hdist
  rw [shexEngineVerdict_eq, shexStdVerdict_eq]
  have hmatch : (shexMatch (outgoingArcs g n) shape.constraints []).1 =
      shape.constraints.all
        (fun c => boundsOk c (eligibleAll (outgoingArcs g n) c).length) :=
    shex_match_ok_eq shape.constraints (outgoingArcs g n) [] hdist
      (fun x hxmem _ _ => absurd hxmem (List.not_mem_nil))
  have hconsumed : (shexMatch (outgoingArcs g n) shape.constraints []).1 = true →
      (shexMatch (outgoingArcs g n) shape.constraints []).2 =
        eligibleUnion shape.constraints (outgoingArcs g n) := by
    intro h
    have := shex_match_consumed_exact shape.constraints (outgoingArcs g n) [] hdist
      (fun x hxmem _ _ => absurd hxmem (List.not_mem_nil)) h
    simpa using this
  cases hok : (shexMatch (outgoingArcs g n) shape.constraints []).1
  · -- the matcher failed: both verdicts are false (the standard's count
    -- conjunct IS the matcher's conjunction)
    rw [hmatch] at hok
    have hstd : shape.constraints.all (fun c => countOk c (outgoingArcs g n)) = false := hok
    rw [hstd]
    simp
  · -- the matcher succeeded: its consumed set is the eligible union, and
    -- per arc the closed tests decide the same
    have hc : (shexMatch (outgoingArcs g n) shape.constraints []).2 =
        eligibleUnion shape.constraints (outgoingArcs g n) := hconsumed hok
    have hstd : shape.constraints.all (fun c => countOk c (outgoingArcs g n)) = true := by
      show shape.constraints.all
          (fun c => boundsOk c (eligibleAll (outgoingArcs g n) c).length) = true
      rwa [← hmatch]
    rw [hc, hstd]
    simp only [Bool.true_and]
    congr 1
    apply all_eq_pointwise
    intro a ha
    rw [isConsumed_union_eq_anyEligible shape.constraints (outgoingArcs g n) a ha]
    rw [bool_or_comm]

theorem shex_map_conforms (shape : ShExShape) (g : List Triple)
    (entries : List ShExEntry) :
    (entries.map
        (fun e => ({ node := e.node, shape := e.shape, conforms := shexEngineVerdict shape g e.node } : ShExNodeResult))).map
        ShExNodeResult.conforms
      = entries.map (fun e => shexEngineVerdict shape g e.node) := by
  induction entries with
  | nil => rfl
  | cons _ _ _ => simp

theorem shex_reports_exactly_declared :
    ∀ (shape : ShExShape) (g : List Triple) (entries : List ShExEntry),
      predicatesDistinct shape.constraints →
      ((shexEngineReport shape g entries).results.map ShExNodeResult.conforms =
        shexDeclaredVerdicts shape g entries) ∧
      ((shexEngineReport shape g entries).conforms =
        (shexDeclaredVerdicts shape g entries).all (fun b => b)) := by
  intro shape g entries hdist
  constructor
  · have h1 : (shexEngineReport shape g entries).results.map ShExNodeResult.conforms
        = entries.map (fun e => shexEngineVerdict shape g e.node) :=
      shex_map_conforms shape g entries
    rw [h1]
    exact map_congr (fun e => shexEngineVerdict shape g e.node)
      (fun e => shexStdVerdict shape g e.node)
      (fun e => shex_verdicts_are_exact shape g e.node hdist) entries
  · have hres : (shexEngineReport shape g entries).results
        = entries.map
            (fun e => ({ node := e.node, shape := e.shape, conforms := shexEngineVerdict shape g e.node } : ShExNodeResult)) := rfl
    have hconf : (shexEngineReport shape g entries).conforms
        = (shexEngineReport shape g entries).results.all ShExNodeResult.conforms := rfl
    have h2 : (shexEngineReport shape g entries).conforms
        = entries.all (fun e => shexEngineVerdict shape g e.node) := by
      rw [hconf, hres]
      have hstep : ∀ (l : List ShExEntry),
          (l.map (fun e => ({ node := e.node, shape := e.shape, conforms := shexEngineVerdict shape g e.node } : ShExNodeResult))).all ShExNodeResult.conforms = l.all (fun e => shexEngineVerdict shape g e.node) := by
        intro l
        induction l with
        | nil => rfl
        | cons e es ih =>
          rw [List.map_cons, all_cons_eq, all_cons_eq, ih]
      exact hstep entries
    have h3 : entries.all (fun e => shexEngineVerdict shape g e.node)
        = entries.all (fun e => shexStdVerdict shape g e.node) :=
      all_congr (fun e => shexEngineVerdict shape g e.node)
        (fun e => shexStdVerdict shape g e.node)
        (fun e => shex_verdicts_are_exact shape g e.node hdist) entries
    have h4 : entries.all (fun e => shexStdVerdict shape g e.node)
        = (shexDeclaredVerdicts shape g entries).all (fun b => b) :=
      (all_map (fun b => b) (fun e => shexStdVerdict shape g e.node) entries).symm
    rw [h2, h3, h4]

-- ── The row's theorem ───────────────────────────────────────────────────────

theorem shacl_shex_validation_semantics :
    (∀ (shapes : List ShaclShape) (g : List Triple),
        (shaclEngineReport shapes g).results = declaredShaclViolations shapes g ∧
        (shaclEngineReport shapes g).conforms =
          (declaredShaclViolations shapes g).isEmpty) ∧
    (∀ (shape : ShExShape) (g : List Triple) (entries : List ShExEntry),
        predicatesDistinct shape.constraints →
        ((shexEngineReport shape g entries).results.map ShExNodeResult.conforms =
          shexDeclaredVerdicts shape g entries) ∧
        ((shexEngineReport shape g entries).conforms =
          (shexDeclaredVerdicts shape g entries).all (fun b => b))) :=
  ⟨fun shapes g =>
    ⟨shacl_reports_exactly_declared shapes g, shacl_report_conforms_derived shapes g⟩,
   fun shape g entries hdist =>
    ⟨(shex_reports_exactly_declared shape g entries hdist).1,
     (shex_reports_exactly_declared shape g entries hdist).2⟩⟩

-- ── The committed battery and the planted refusals ──────────────────────────

/-- One SHACL check case: the shapes and graph, the report the validator
produced, and the violations the standard declares. The checker accepts
exactly when the report IS the declared set (nothing invented, nothing
missed) and `conforms` is derived from it. -/
structure ShaclCase where
  name : String
  shapes : List ShaclShape
  graph : List Triple
  reported : ShaclReport
  declared : List ShaclViolation

def checkShaclCase (c : ShaclCase) : Bool :=
  c.reported.results == c.declared && c.reported.conforms == c.declared.isEmpty

def hvShape : ShaclShape :=
  { shape := .n0, focus := .n0, path := none, minCount := none, maxCount := none,
    hasValue := some .n0, allowed := none }

def hvShapeMissing : ShaclShape :=
  { shape := .n0, focus := .n0, path := none, minCount := none, maxCount := none,
    hasValue := some .n3, allowed := none }

def minShape : ShaclShape :=
  { shape := .n1, focus := .n0, path := some .p0, minCount := some 2, maxCount := none,
    hasValue := none, allowed := none }

def maxShape : ShaclShape :=
  { shape := .n2, focus := .n0, path := some .p0, minCount := none, maxCount := some 1,
    hasValue := none, allowed := none }

def inShape : ShaclShape :=
  { shape := .n3, focus := .n0, path := some .p1, minCount := none, maxCount := none,
    hasValue := none, allowed := some [.n2] }

def gEmpty : List Triple := []

def gOne : List Triple :=
  [ { subject := .n0, predicate := .p0, object := .n1 } ]

def gTwo : List Triple :=
  [ { subject := .n0, predicate := .p0, object := .n1 }
  , { subject := .n0, predicate := .p0, object := .n2 } ]

def gIn : List Triple :=
  [ { subject := .n0, predicate := .p1, object := .n1 }
  , { subject := .n0, predicate := .p1, object := .n3 } ]

def engineShaclCases : List ShaclCase :=
  [ { name := "has-value-met"
    , shapes := [hvShape], graph := gEmpty
    , reported := shaclEngineReport [hvShape] gEmpty
    , declared := [] }
  , { name := "min-count-breach"
    , shapes := [minShape], graph := gOne
    , reported := shaclEngineReport [minShape] gOne
    , declared := [setViolation minShape ccMinCount] }
  , { name := "max-count-breach"
    , shapes := [maxShape], graph := gTwo
    , reported := shaclEngineReport [maxShape] gTwo
    , declared := [setViolation maxShape ccMaxCount] }
  , { name := "has-value-missing"
    , shapes := [hvShapeMissing], graph := gEmpty
    , reported := shaclEngineReport [hvShapeMissing] gEmpty
    , declared := [setViolation hvShapeMissing ccHasValue] }
  , { name := "in-breach-two-offenders"
    , shapes := [inShape], graph := gIn
    , reported := shaclEngineReport [inShape] gIn
    , declared :=
        [ valueViolation inShape ccIn .n1
        , valueViolation inShape ccIn .n3 ] }
  , { name := "multi-shape-combined"
    , shapes := [minShape, inShape], graph := gIn
    , reported := shaclEngineReport [minShape, inShape] gIn
    , declared :=
        [ setViolation minShape ccMinCount
        , valueViolation inShape ccIn .n1
        , valueViolation inShape ccIn .n3 ] } ]

/-- The planted refusals: an INVENTED violation (a result no declared
component defines), a MISSED violation (a declared breach the report
drops), and a `conforms` flag that disagrees with the report's own
results. The checker refuses every one. -/
def plantedShaclCases : List ShaclCase :=
  [ { name := "invented-violation"
    , shapes := [minShape], graph := gOne
    , reported :=
        { conforms := false
        , results :=
            [ setViolation minShape ccMinCount
            , { focus := .n0, shape := .n1, component := ccMaxCount, value := none } ] }
    , declared := [setViolation minShape ccMinCount] }
  , { name := "missed-violation"
    , shapes := [minShape], graph := gOne
    , reported := { conforms := true, results := [] }
    , declared := [setViolation minShape ccMinCount] }
  , { name := "conforms-disagrees-with-results"
    , shapes := [hvShape], graph := gEmpty
    , reported := { conforms := false, results := [] }
    , declared := [] } ]

theorem shacl_engine_cases_are_exact :
    engineShaclCases.all checkShaclCase = true := by
  decide

theorem shacl_planted_cases_are_refused :
    plantedShaclCases.all (fun c => checkShaclCase c = false) = true := by
  decide

-- ── The ShEx battery ────────────────────────────────────────────────────────

/-- One ShEx check case: the shape, graph and shape map, the report the
validator produced, and the per-entry verdicts the standard declares. -/
structure ShExCase where
  name : String
  shape : ShExShape
  graph : List Triple
  entries : List ShExEntry
  reported : ShExReport
  declared : List Bool

def checkShexCase (c : ShExCase) : Bool :=
  c.reported.results.map ShExNodeResult.conforms == c.declared &&
    c.reported.conforms == c.declared.all (fun b => b)

def cardShape : ShExShape :=
  { closed := false, extra := [], constraints :=
      [ { predicate := .p0, values := none, min := 1, max := some 1 } ] }

def closedShape : ShExShape :=
  { closed := true, extra := [], constraints :=
      [ { predicate := .p0, values := some [.n1], min := 1, max := none } ] }

def closedExtraShape : ShExShape :=
  { closed := true, extra := [.p1], constraints :=
      [ { predicate := .p0, values := some [.n1], min := 1, max := none } ] }

def maxShapeEx : ShExShape :=
  { closed := false, extra := [], constraints :=
      [ { predicate := .p0, values := none, min := 0, max := some 1 } ] }

/-- An OPEN shape — the closed-shape condition does not apply to it: the
engine's `match_shape` checks leftovers only `if shape.closed`, and the
standard defines closedness the same way. -/
def openShape : ShExShape :=
  { closed := false, extra := [], constraints :=
      [ { predicate := .p0, values := none, min := 1, max := none } ] }

def gArc : List Triple :=
  [ { subject := .n0, predicate := .p0, object := .n1 } ]

def gArcs : List Triple :=
  [ { subject := .n0, predicate := .p0, object := .n1 }
  , { subject := .n0, predicate := .p0, object := .n2 } ]

def gClosed : List Triple :=
  [ { subject := .n0, predicate := .p0, object := .n1 }
  , { subject := .n0, predicate := .p0, object := .n2 } ]

def gExtra : List Triple :=
  [ { subject := .n0, predicate := .p0, object := .n1 }
  , { subject := .n0, predicate := .p1, object := .n3 } ]

def eN0 : ShExEntry := { node := .n0, shape := "S0" }

def engineShexCases : List ShExCase :=
  [ { name := "conforms"
    , shape := cardShape, graph := gArc, entries := [eN0]
    , reported := shexEngineReport cardShape gArc [eN0]
    , declared := [true] }
  , { name := "cardinality-breach"
    , shape :=
        { closed := false, extra := [], constraints :=
            [ { predicate := .p0, values := none, min := 2, max := none } ] }
    , graph := gArc, entries := [eN0]
    , reported := shexEngineReport
        { closed := false, extra := [], constraints :=
            [ { predicate := .p0, values := none, min := 2, max := none } ] }
        gArc [eN0]
    , declared := [false] }
  , { name := "closed-rejects-unmentioned"
    , shape := closedShape, graph := gClosed, entries := [eN0]
    , reported := shexEngineReport closedShape gClosed [eN0]
    , declared := [false] }
  , { name := "closed-extra-allowed"
    , shape := closedExtraShape, graph := gExtra, entries := [eN0]
    , reported := shexEngineReport closedExtraShape gExtra [eN0]
    , declared := [true] }
  , { name := "max-breach"
    , shape := maxShapeEx, graph := gArcs, entries := [eN0]
    , reported := shexEngineReport maxShapeEx gArcs [eN0]
    , declared := [false] }
  , { name := "open-shape-ignores-unmentioned-arc"
    , shape := openShape, graph := gExtra, entries := [eN0]
    , reported := shexEngineReport openShape gExtra [eN0]
    , declared := [true] } ]

/-- The planted refusals: an entry verdict INVENTED (a conforming entry
reported non-conforming) and an entry verdict MISSED (a breaching entry
reported conforming). The checker refuses every one. -/
def plantedShexCases : List ShExCase :=
  [ { name := "invented-verdict"
    , shape := cardShape, graph := gArc, entries := [eN0]
    , reported :=
        { conforms := false
        , results := [ { node := .n0, shape := "S0", conforms := false } ] }
    , declared := [true] }
  , { name := "missed-verdict"
    , shape :=
        { closed := false, extra := [], constraints :=
            [ { predicate := .p0, values := none, min := 2, max := none } ] }
    , graph := gArc, entries := [eN0]
    , reported :=
        { conforms := true
        , results := [ { node := .n0, shape := "S0", conforms := true } ] }
    , declared := [false] } ]

theorem shex_engine_cases_are_exact :
    engineShexCases.all checkShexCase = true := by
  decide

theorem shex_planted_cases_are_refused :
    plantedShexCases.all (fun c => checkShexCase c = false) = true := by
  decide

end ShapeValidation
