/-
MEDULLA-FEDERATED-QUERY-R757.1 — the query-rewrite model.

`fq/rewrite_rules_are_sound`: every rewrite rule of the query rewriter
preserves the answer set over the source schemas — a rewritten query
returns exactly the answers the original query returns.

What is modelled (scope stated in the row text and the plan's dated
amendment, 2026-12-14): the engine's answer-preserving federation
rewrites — the bind-join key pushdown and the limit pushdown of
`crates/medulla-federation/src/federation_opt/plan_evolution.rs`, whose
answer-preservation the engine's own
`a_verified_pushdown_narrows_the_transfer_without_changing_the_answer`
(`crates/medulla-plan/src/engine_peer_tests.rs`) states. The rewrite
rules are referenced as data (`RewriteRule` below). The model is finite
and computational: no mathlib, no network, the pinned toolchain only.

Out of scope, stated and never silent: the R706 policy rewrites (they
change the answer set by design) and the R058.8 follow-up rewrite
(planner-driven, not a fixed rule set).

The key pushdown preserves under its stated condition (the pushed key
set covers the join keys: the source-side filter drops only rows the
join would discard anyway — filter interaction). The limit pushdown
preserves under the join-coverage invariant the bind-join path verifies
(every served row's key is a join key, so the source-side limit removes
only rows the join would discard anyway). A rule outside these
conditions is answer-changing, and the model's checker (`checkCase`)
refuses it — the planted cases below are exactly that, and the bound
test drives the refusal.

Filename deviation (recorded): the row's planned file name
`formal/models/query-rewrites.lean` — a hyphen is not a valid Lean
module name, so the module is `query_rewrites`.
-/

namespace QueryRewrites

-- The finite key domain of the modelled source schemas.
inductive Key where
  | k0
  | k1
  | k2
  deriving DecidableEq, BEq, Repr

-- A source row: the join key with its payload. An `abbrev` so the BEq /
-- DecidableEq instances of the underlying product synthesize.
abbrev Row := Key × Nat

-- The federated read plan the rewrites act on: what the source fetches
-- (`fetchKeys`, `sourceLimit` — both `none` before a pushdown), which
-- keys the local join keeps (`joinKeys`), and the final row limit
-- (`limit`).
structure Plan where
  fetchKeys : Option (List Key)
  sourceLimit : Option Nat
  joinKeys : List Key
  limit : Option Nat

-- The unpushed plan a rewrite starts from: the bind-join path fetches
-- the source whole and pushes filters/limits down.
def Plan.unpushed (joinKeys : List Key) (limit : Option Nat) : Plan :=
  { fetchKeys := none, sourceLimit := none, joinKeys := joinKeys, limit := limit }

def filterByKey (ks : List Key) (xs : List Row) : List Row :=
  xs.filter (fun r => ks.contains r.1)

def applyLimit (n : Option Nat) (xs : List Row) : List Row :=
  match n with
  | none => xs
  | some m => xs.take m

def fetchFilter (p : Plan) (source : List Row) : List Row :=
  match p.fetchKeys with
  | none => source
  | some ks => filterByKey ks source

-- The answer set of a plan over a source: fetch (source-side filter and
-- limit), join against the local keys, final limit.
def answers (p : Plan) (source : List Row) : List Row :=
  applyLimit p.limit
    (filterByKey p.joinKeys
      (applyLimit p.sourceLimit (fetchFilter p source)))

-- The engine's answer-preserving rewrite rules, as data.
inductive RewriteRule where
  -- Push the key set down as the source-side fetch filter.
  | keyPushdown (ks : List Key)
  -- Push the plan's own row limit down to the source fetch.
  | limitPushdown

def apply (rule : RewriteRule) (p : Plan) : Plan :=
  match rule with
  | .keyPushdown ks => { p with fetchKeys := some ks }
  | .limitPushdown => { p with sourceLimit := p.limit }

-- The condition a key pushdown carries: every key the join keeps is in
-- the pushed set, so the source-side filter drops only rows the join
-- would discard anyway. Stated through `contains` — the same predicate
-- the decidable form and the filter lemmas below consume.
def joinKeysPushed (ks : List Key) (p : Plan) : Prop :=
  ∀ k, p.joinKeys.contains k = true → ks.contains k = true

-- The condition a limit pushdown carries: the join covers the source —
-- every served row's key is a join key (the invariant the bind-join
-- path verifies over the local side).
def joinCovers (p : Plan) (source : List Row) : Prop :=
  ∀ r ∈ source, p.joinKeys.contains r.1 = true

-- The preservation condition each rule carries, stated in the model and
-- never silent.
def soundCondition (rule : RewriteRule) (p : Plan) (source : List Row) : Prop :=
  match rule with
  | .keyPushdown ks => joinKeysPushed ks p
  | .limitPushdown => joinCovers p source

-- The decidable form of the rule's condition.
def soundConditionBool (rule : RewriteRule) (p : Plan) (source : List Row) : Bool :=
  match rule with
  | .keyPushdown ks => p.joinKeys.all (fun k => ks.contains k)
  | .limitPushdown => source.all (fun r => p.joinKeys.contains r.1)

-- One check case: a rule over an unpushed plan and a source.
structure Case where
  name : String
  rule : RewriteRule
  plan : Plan
  source : List Row

-- The checker: a case is sound exactly when the plan is unpushed (the
-- rewrite's precondition), the rule's condition holds, and the rewritten
-- plan's answer set equals the original's. A planted answer-changing
-- rule fails this check — the refusal the bound test drives.
def checkCase (c : Case) : Bool :=
  c.plan.fetchKeys = none && c.plan.sourceLimit = none &&
    soundConditionBool c.rule c.plan c.source &&
    (answers (apply c.rule c.plan) c.source == answers c.plan c.source)

-- ── The preservation proofs ─────────────────────────────────────────────────

-- Filter absorption, stated over abstract predicates: if `pk` keeps
-- everything `pj` keeps, filtering by `pk` then `pj` equals filtering by
-- `pj` alone. Over abstract predicates the cons-step unification is
-- first-order — the projection form `ks.contains r.fst` makes the
-- elaborator split the predicate and the key, which the `List Row`
-- filter then cannot match.
theorem filter_absorb :
    ∀ (pj pk : Row → Bool) (source : List Row),
      (∀ x, pj x = true → pk x = true) →
      List.filter pj (List.filter pk source) = List.filter pj source := by
  intro pj pk source h
  induction source with
  | nil => rfl
  | cons r rs ih =>
    -- `ih` is the bare equation: `h` does not depend on `source`.
    by_cases hjr : pj r = true
    · -- the join keeps r; the pushed set keeps it too (its condition covers r)
      have hkr : pk r = true := h r hjr
      simp only [List.filter_cons_of_pos hkr, List.filter_cons_of_pos hjr, ih]
    · -- the join drops r; the pushed filter's verdict on r is irrelevant —
      -- both sides drop r, and the IH finishes.
      rw [List.filter_cons_of_neg hjr]
      by_cases hkr : pk r = true
      · rw [List.filter_cons_of_pos hkr, List.filter_cons_of_neg hjr, ih]
      · rw [List.filter_cons_of_neg hkr, ih]

-- The filter interaction a key pushdown rests on: when every key the
-- join keeps is in the pushed set, filtering by the join keys after
-- filtering by the pushed set equals filtering by the join keys alone.
theorem filter_join_of_subset :
    ∀ (ks joinKeys : List Key) (source : List Row),
      (∀ k, joinKeys.contains k = true → ks.contains k = true) →
      filterByKey joinKeys (filterByKey ks source) = filterByKey joinKeys source :=
  fun ks joinKeys source h =>
    filter_absorb (fun x => joinKeys.contains x.fst)
      (fun x => ks.contains x.fst) source (fun x hx => h x.fst hx)

-- The coverage fact a limit pushdown rests on: when every served row's
-- key is a join key, the join filter is the identity.
theorem filter_of_covers :
    ∀ (joinKeys : List Key) (source : List Row),
      (∀ r ∈ source, joinKeys.contains r.1 = true) →
      filterByKey joinKeys source = source := by
  intro joinKeys source h
  induction source with
  | nil => rfl
  | cons r rs ih =>
    -- `h` depends on `source`, so the IH takes the tail hypothesis.
    have hr : joinKeys.contains r.1 = true := h r List.mem_cons_self
    have hrs : ∀ s ∈ rs, joinKeys.contains s.1 = true :=
      fun s hs => h s (List.mem_cons.mpr (Or.inr hs))
    calc
      filterByKey joinKeys (r :: rs)
          = r :: filterByKey joinKeys rs := List.filter_cons_of_pos hr
      _ = r :: rs := by rw [ih hrs]

-- Taking the same bound twice is taking it once.
theorem take_take_same :
    ∀ (m : Nat) (xs : List Row), (xs.take m).take m = xs.take m := by
  intro m xs
  rw [List.take_take]
  simp

-- The source-side limit under coverage: filtering a taken prefix equals
-- taking the prefix (every row of the prefix is covered).
theorem filter_take_of_covers :
    ∀ (joinKeys : List Key) (m : Nat) (source : List Row),
      (∀ r ∈ source, joinKeys.contains r.1 = true) →
      filterByKey joinKeys (source.take m) = source.take m :=
  fun joinKeys m source h =>
    filter_of_covers joinKeys (source.take m)
      (fun r hr => h r (List.mem_of_mem_take hr))

theorem rewrite_rules_are_sound :
    ∀ (rule : RewriteRule) (p : Plan) (source : List Row),
      soundCondition rule p source →
      p.fetchKeys = none → p.sourceLimit = none →
      answers (apply rule p) source = answers p source := by
  intro rule p source hcond hfetch hslimit
  cases p with
  | mk fetchKeys sourceLimit joinKeys limit =>
    subst hfetch hslimit
    cases rule with
    | keyPushdown ks =>
      have hsub : ∀ k, joinKeys.contains k = true → ks.contains k = true := hcond
      cases limit with
      | none =>
        show filterByKey joinKeys (filterByKey ks source) = filterByKey joinKeys source
        exact filter_join_of_subset ks joinKeys source hsub
      | some m =>
        show
          (filterByKey joinKeys (filterByKey ks source)).take m =
            (filterByKey joinKeys source).take m
        rw [filter_join_of_subset ks joinKeys source hsub]
    | limitPushdown =>
      have hcov : ∀ r ∈ source, joinKeys.contains r.1 = true := hcond
      cases limit with
      | none => rfl
      | some m =>
        have h1 : filterByKey joinKeys source = source :=
          filter_of_covers joinKeys source hcov
        have h2 : filterByKey joinKeys (source.take m) = source.take m :=
          filter_take_of_covers joinKeys m source hcov
        have h3 : (source.take m).take m = source.take m := take_take_same m source
        show
          (filterByKey joinKeys (source.take m)).take m =
            (filterByKey joinKeys source).take m
        rw [h2, h3, h1]

-- ── The committed battery and the planted refusals ──────────────────────────

-- The engine's rewrite battery: every case is a sound application of one
-- of the engine's rules over an unpushed plan.
def engineCases : List Case :=
  [ { name := "key-pushdown-exact"
    , rule := .keyPushdown [ .k0, .k1 ]
    , plan := Plan.unpushed [ .k0, .k1 ] none
    , source := [ ( .k0, 0 ), ( .k1, 1 ), ( .k2, 2 ) ] }
  , { name := "key-pushdown-superset"
    , rule := .keyPushdown [ .k0, .k1, .k2 ]
    , plan := Plan.unpushed [ .k0, .k1 ] (some 1)
    , source := [ ( .k0, 0 ), ( .k1, 1 ), ( .k2, 2 ) ] }
  , { name := "limit-pushdown-covered"
    , rule := .limitPushdown
    , plan := Plan.unpushed [ .k1, .k2 ] (some 2)
    , source := [ ( .k1, 1 ), ( .k2, 2 ) ] }
  , { name := "limit-pushdown-covered-no-limit"
    , rule := .limitPushdown
    , plan := Plan.unpushed [ .k0, .k1 ] none
    , source := [ ( .k0, 0 ), ( .k1, 1 ) ] } ]

-- The planted answer-changing rules: well-formed applications of the
-- engine's rule grammar that break the rule's preservation condition —
-- and so the answer set. The checker must refuse every one.
def plantedCases : List Case :=
  [ { name := "key-pushdown-proper-subset"
    , rule := .keyPushdown [ .k0 ]
    , plan := Plan.unpushed [ .k0, .k1 ] none
    , source := [ ( .k0, 0 ), ( .k1, 1 ) ] }
  , { name := "limit-pushdown-uncovered"
    , rule := .limitPushdown
    , plan := Plan.unpushed [ .k1, .k2 ] (some 1)
    , source := [ ( .k0, 0 ), ( .k1, 1 ), ( .k2, 2 ) ] } ]

theorem engine_cases_are_sound : engineCases.all checkCase = true := by
  decide

theorem planted_cases_are_refused :
    plantedCases.all (fun c => checkCase c = false) = true := by
  decide

end QueryRewrites
