import Lean

/-!
# Policy evaluation is total — MEDULLA-IDENTITY-R764.2

`eid/policy_evaluation_is_total`: every input to the policy evaluator yields
an allow or a deny with a typed reason; no input falls through, and no
decision is silent.

This file mirrors `crates/medulla-server-api-knob-config/src/authority_context.rs`:

* `VerifiedRequestContext::allows_action` — the scope gate: the global `*`
  scope, an exact scope, or a domain wildcard (`graph:*` covering
  `graph:read`). The engine's wildcard test walks `match_indices(':')` and
  compares each colon-prefix against the stripped wildcard domains; the model
  states the same test as "the action starts with the scope's domain followed
  by a colon", which is the same prefixes.
* `VerifiedRequestContext::allows_method` — the five ordered steps: the scope
  gate, then `kg:admin`, then the coarse admin-only string classification,
  then `kg:write` for a mutating method, then `kg:read || kg:write`.
* `coarse_kg_admin_only` — the six string tests (`admin:`/`security:`/
  `observe:` prefixes; `:admin`/`:control`/`:shared:write` suffixes).

The model replaces the engine's `bool` with a typed `Decision`: every allow
names the grant that cleared it and every deny names the rule that refused
it, in the engine's own order. `decide` is a plain cascade of decidable
tests, so it is total by construction — and the theorem below states exactly
the row's claim: for every input the result is one of the two typed
constructors. There is no third outcome, no unhandled branch and no silent
decision.

The Boolean view the engine returns is the projection `Decision.allowed`; the
committed differential cells (`formal/models/identity_cases.lean`, emitted by
`scripts/export_identity_models.py`) pin `decide` on generated
(principal, tenant, method) cells against the generator's mirror of the real
evaluator, and the Rust binding test replays the real `allows_method` over the
same cells.

String operations are the kernel-reducible forms of the engine's: `take` +
`toString` for prefix tests, `drop` + `toString` for suffix tests, Prop
equality under `decide` for membership (`startsWith`/`endsWith`/`splitOn`
are opaque to the kernel and would stall every decided cell).

Lean core only (no mathlib). No `sorry`, `admit`, `native_decide` or `axiom`.
-/

namespace Formal

namespace Policy

/-- The scopes a verified context carries (`scope_index`). -/
abbrev Scopes := List String

/-- Exact-scope membership: the engine's `scope_index.contains`. -/
def hasScope (scopes : Scopes) (scope : String) : Bool :=
  scopes.any fun held => decide (held = scope)

/-- Whether a scope is a domain wildcard `d:*`; the engine strips the `:*`
suffix once when it builds `scope_wildcard_domains`. -/
def isWildcardScope (scope : String) : Bool :=
  decide ((scope.take (scope.length - 2)).toString ++ ":*" = scope)

/-- The domain a wildcard scope carries (the engine's stripped suffix). -/
def wildcardDomain (scope : String) : String :=
  (scope.take (scope.length - 2)).toString

/-- The action starts with `domain` followed by a colon — exactly the prefixes
the engine's `match_indices(':')` walk would test against the wildcard
domains. -/
def startsDomain (action domain : String) : Bool :=
  decide ((action.take (domain.length + 1)).toString = domain ++ ":")

/-- The engine's wildcard branch of `allows_action`: any held wildcard scope
whose domain the action starts with. -/
def wildcardHit (scopes : Scopes) (action : String) : Bool :=
  scopes.any fun scope => isWildcardScope scope && startsDomain action (wildcardDomain scope)

/-- The engine's `allows_action`: the global scope, the exact action, or a
domain wildcard. -/
def allowsAction (scopes : Scopes) (action : String) : Bool :=
  hasScope scopes "*" || hasScope scopes action || wildcardHit scopes action

/-- Prefix test in kernel-reducible form (`String.startsWith` is opaque to the
kernel). -/
def startsWithAct (action pre : String) : Bool :=
  decide ((action.take pre.length).toString = pre)

/-- Suffix test in kernel-reducible form (`String.endsWith` is opaque to the
kernel). -/
def endsWithAct (action suf : String) : Bool :=
  decide ((action.drop (action.length - suf.length)).toString = suf)

/-- `coarse_kg_admin_only`: the six string tests. A coarse `kg:write` grant
must never authorize an action with one of these shapes; exact fine-grained
scopes and `kg:admin` still clear them. -/
def coarseKgAdminOnly (action : String) : Bool :=
  startsWithAct action "admin:"
    || startsWithAct action "security:"
    || endsWithAct action ":admin"
    || endsWithAct action ":control"
    || endsWithAct action ":shared:write"
    || startsWithAct action "observe:"

/-! ## The typed decision -/

/-- Which grant cleared a decision (the typed reason of an allow), in the
engine's own checking order. -/
inductive AllowReason where
  | globalScope
  | exactScope
  | wildcardDomain
  | adminAggregate
  | writeAggregate
  | readAggregate
  deriving DecidableEq, BEq, Repr

/-- Which rule refused a decision (the typed reason of a deny). -/
inductive DenyReason where
  | adminOnlyAction
  | writeNotHeld
  | readNotHeld
  deriving DecidableEq, BEq, Repr

/-- The typed verdict. Every decision is one of these two constructors — the
inductive has no third inhabitant, which is the model's form of "no input
falls through and no decision is silent". -/
inductive Decision where
  | allow (reason : AllowReason)
  | deny (reason : DenyReason)
  deriving DecidableEq, BEq, Repr

/-- The Boolean view the engine's `allows_method` returns. -/
def Decision.allowed (decision : Decision) : Bool :=
  match decision with
  | .allow _ => true
  | .deny _ => false

/-- `allows_method` as a typed total function: the engine's five ordered
steps, each branch naming its typed reason. A plain cascade of decidable
tests, so total by construction. -/
def decide (scopes : Scopes) (action : String) (mutates : Bool) : Decision :=
  if hasScope scopes "*" then
    .allow .globalScope
  else if hasScope scopes action then
    .allow .exactScope
  else if wildcardHit scopes action then
    .allow .wildcardDomain
  else if hasScope scopes "kg:admin" then
    .allow .adminAggregate
  else if coarseKgAdminOnly action then
    .deny .adminOnlyAction
  else if mutates then
    if hasScope scopes "kg:write" then
      .allow .writeAggregate
    else
      .deny .writeNotHeld
  else
    if hasScope scopes "kg:read" || hasScope scopes "kg:write" then
      .allow .readAggregate
    else
      .deny .readNotHeld

/-! ## The theorems -/

/-- **`eid/policy_evaluation_is_total`** (MEDULLA-IDENTITY-R764.2): every
input to the policy evaluator yields an allow or a deny with a typed reason.
No input falls through, and no decision is silent: the result is always one
of the two typed constructors. -/
theorem eid_policy_evaluation_is_total (scopes : Scopes) (action : String)
    (mutates : Bool) :
    (∃ reason, decide scopes action mutates = .allow reason) ∨
      (∃ reason, decide scopes action mutates = .deny reason) := by
  cases h : decide scopes action mutates with
  | allow reason => exact Or.inl ⟨reason, rfl⟩
  | deny reason => exact Or.inr ⟨reason, rfl⟩

/-- Every decision carries its reason: the projection never erases it. -/
theorem allowed_is_decided (decision : Decision) :
    (decision.allowed = true ∧ ∃ reason, decision = .allow reason) ∨
      (decision.allowed = false ∧ ∃ reason, decision = .deny reason) := by
  cases decision with
  | allow reason =>
      exact Or.inl ⟨rfl, reason, rfl⟩
  | deny reason =>
      exact Or.inr ⟨rfl, reason, rfl⟩

/-- Destructuring an `or`-chain that is false: every operand is false. -/
theorem or3_false (a b c : Bool) (h : (a || b || c) = false) :
    a = false ∧ b = false ∧ c = false := by
  cases a <;> cases b <;> cases c
  · exact ⟨rfl, rfl, rfl⟩
  · simp at h
  · simp at h
  · simp at h
  · simp at h
  · simp at h
  · simp at h
  · simp at h

/-- A coarse admin-only action is refused unless a fine grant cleared it
first: without the scope gate, without `kg:admin`, the typed reason is
`adminOnlyAction` — the engine's step 3, typed. -/
theorem admin_only_action_is_refused (scopes : Scopes) (action : String) (mutates : Bool)
    (hcoarse : coarseKgAdminOnly action = true)
    (hnofine : allowsAction scopes action = false)
    (hnoadmin : hasScope scopes "kg:admin" = false) :
    decide scopes action mutates = .deny .adminOnlyAction := by
  have hfine : hasScope scopes "*" = false ∧ hasScope scopes action = false ∧
      wildcardHit scopes action = false :=
    or3_false _ _ _ hnofine
  simp [decide, hfine.1, hfine.2.1, hfine.2.2, hnoadmin, hcoarse]

/-- A mutating method needs `kg:write` once the fine gates and `kg:admin`
are absent and the action is not admin-only: the engine's step 4, typed. -/
theorem mutating_method_needs_write_scope (scopes : Scopes) (action : String)
    (hnoexact : hasScope scopes "*" = false)
    (hnoaction : hasScope scopes action = false)
    (hnowild : wildcardHit scopes action = false)
    (hnoadmin : hasScope scopes "kg:admin" = false)
    (hnocoarse : coarseKgAdminOnly action = false)
    (hwrite : hasScope scopes "kg:write" = false) :
    decide scopes action true = .deny .writeNotHeld := by
  simp [decide, hnoexact, hnoaction, hnowild, hnoadmin, hnocoarse, hwrite]

/-- A non-mutating method needs `kg:read` or `kg:write` once the earlier
gates are absent: the engine's step 5, typed. -/
theorem reading_method_needs_a_read_gate (scopes : Scopes) (action : String)
    (hnoexact : hasScope scopes "*" = false)
    (hnoaction : hasScope scopes action = false)
    (hnowild : wildcardHit scopes action = false)
    (hnoadmin : hasScope scopes "kg:admin" = false)
    (hnocoarse : coarseKgAdminOnly action = false)
    (hread : hasScope scopes "kg:read" = false)
    (hwrite : hasScope scopes "kg:write" = false) :
    decide scopes action false = .deny .readNotHeld := by
  simp [decide, hnoexact, hnoaction, hnowild, hnoadmin, hnocoarse, hread, hwrite]

/-- The exact scope clears the engine's step 2 when the global scope is
absent: `allows_method`'s second check, typed. -/
theorem exact_scope_allows (scopes : Scopes) (action : String)
    (hglobal : hasScope scopes "*" = false)
    (hexact : hasScope scopes action = true) :
    decide scopes action true = .allow .exactScope := by
  simp [decide, hglobal, hexact]

/-- The global scope clears the engine's step 1 ahead of everything. -/
theorem global_scope_allows (scopes : Scopes) (action : String) (mutates : Bool)
    (hglobal : hasScope scopes "*" = true) :
    decide scopes action mutates = .allow .globalScope := by
  simp [decide, hglobal]

end Policy

end Formal
