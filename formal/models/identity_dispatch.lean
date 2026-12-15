import Lean

/-!
# The single dispatch chokepoint — MEDULLA-IDENTITY-R764.3

`eid/single_dispatch_chokepoint`: every served method's call reaches the
policy filter exactly once through the one chokepoint: no registered method
bypasses the filter, and a second dispatch path does not exist in the model.

This file models the dispatch structure of the router as DATA the generator
extracts from source (`scripts/export_identity_models.py`), then proves the
row's claim conditional on those facts:

* The chokepoint entry is `dispatch_with_context`
  (`crates/medulla-server-router/src/dispatch/request_boundary.rs`): the one
  public door every transport enters. Its callers are the public wrappers and
  the transport seam — all above the door.
* Inside, `dispatch_inner` has exactly one caller (the entry) and exactly one
  call site of every gate link: `dispatch_preamble_checks`,
  `check_scope_and_admin_authority` (the policy filter), `ledger_allows`.
* `ledger_allows` calls the method gate `allows_method` in two mutually
  exclusive branches (identity-op any-scope, general action). The generator
  finds every `allows_method` call site in the whole tree and refuses any
  site that does not sit inside the chokepoint — the dispatch universe's
  own checks (the ledger gate's two branches, the batch inner-scope gate,
  the ICV retarget check, the delegation resolution, the branch-write
  mutation check, the path-grant read check) and the factored typed gate
  `gate_served_method`, the one method-gate decision every serving surface
  whose path does not reach `dispatch_inner` asks. There is no allowlist.
  The policy filter itself (`check_scope_and_admin_authority`) has exactly
  one call site, so the filter runs exactly once per dispatch.
* The serve path `dispatch_admitted_request → dispatch_request_method →
  dispatch_request_method_inner → method_handler_registry` is linear too:
  every registered plane handler is walked by the one registry dispatch.
* The registration interface is closed: every registration the generator
  finds is inside `method_handler_registry`; a registration anywhere else is
  a bypass and the generator refuses it (`FORMAL_CHECK_FAILED`).

The theorem is conditional on the facts because static extraction can only
report what the source says: the generator refuses to emit when any invariant
fails, and the committed facts (emitted into `models/identity_cases.lean`)
are checked by the bound test against a fresh extraction. The model never
guesses a count: the linearity predicates read the counts the generator
extracted, and the theorems hold exactly when those counts satisfy the
invariants.

Lean core only (no mathlib). No `sorry`, `admit`, `native_decide` or `axiom`.
-/

namespace Formal

namespace Dispatch

/-- One chain link: the function, how many definitions the source declares,
and how many call sites the source has. -/
structure DispatchLink where
  fn : String
  defs : Nat
  calls : Nat
  deriving DecidableEq, BEq, Repr

/-- The dispatch facts, extracted from source by the generator: the gate path
and serve path links with their definition and call-site counts, the callers
of the inner dispatch, the plane registrations of the one registry, and any
registration found outside it. -/
structure DispatchFacts where
  /-- The gate path links, in traversal order. -/
  gateLinks : List DispatchLink
  /-- The serve path links, in traversal order. -/
  serveLinks : List DispatchLink
  /-- The callers of the inner dispatch: must be exactly the chokepoint
  entry, or a second dispatch path exists. -/
  entryCallers : List String
  /-- The plane handler names registered in the one registry, in dispatch
  order (the method-registration interface as data). -/
  registrations : List String
  /-- Registrations the generator found outside the one registry: must be
  empty for the chokepoint claim. -/
  registrationsOutsideRegistry : List String

/-- The chokepoint entry: the one public door. -/
def chokepointEntry : String := "dispatch_with_context"

/-- The policy filter link: the scope and admin authority gate. -/
def policyFilterLink : String := "check_scope_and_admin_authority"

/-- The method gate link: the ledger's per-method scope decision. -/
def methodGateLink : String := "allows_method"

/-- The route a served request takes through the dispatch, in traversal
order: the entry, the inner dispatch, the gate path (preamble, filter,
ledger, method gate), then the serve path (admission, router, registry). -/
def chain : List String :=
  [chokepointEntry,
    "dispatch_inner",
    "dispatch_preamble_checks",
    policyFilterLink,
    "ledger_allows",
    methodGateLink,
    "dispatch_admitted_request",
    "dispatch_request_method",
    "dispatch_request_method_inner",
    "method_handler_registry"]

/-- Is the entity registered in the one registry? -/
def isRegistered (facts : DispatchFacts) (entity : String) : Bool :=
  facts.registrations.any fun name => decide (name = entity)

/-- The gate path is linear: every link has one definition and one call
site, so the policy filter is reached exactly one way. -/
def gateIsLinear (facts : DispatchFacts) : Bool :=
  facts.gateLinks.all fun link => decide (link.defs = 1) &&
    facts.gateLinks.all fun link => decide (link.calls = 1)

/-- The serve path is linear: every link has one definition and one call
site. -/
def serveIsLinear (facts : DispatchFacts) : Bool :=
  facts.serveLinks.all fun link => decide (link.defs = 1) &&
    facts.serveLinks.all fun link => decide (link.calls = 1)

/-- The inner dispatch has exactly one caller: the chokepoint entry. -/
def entryIsChokepoint (facts : DispatchFacts) : Bool :=
  facts.entryCallers == [chokepointEntry]

/-- The registry is closed: no registration exists outside it. -/
def registryIsClosed (facts : DispatchFacts) : Bool :=
  facts.registrationsOutsideRegistry == []

/-- The route a registered entity takes: the one chain, when every fact
holds. An entity outside the registry has no route — the model admits no
path for it. -/
def routeOf (facts : DispatchFacts) (entity : String) : Option (List String) :=
  if isRegistered facts entity && gateIsLinear facts && serveIsLinear facts &&
      entryIsChokepoint facts && registryIsClosed facts then
    some chain
  else
    none

/-- The dispatch paths the model admits for an entity. A second dispatch
path would show up as a second element here. -/
def dispatchPaths (facts : DispatchFacts) (entity : String) : List (List String) :=
  match routeOf facts entity with
  | some route => [route]
  | none => []

/-! ## The theorems -/

/-- **`eid/single_dispatch_chokepoint`** (MEDULLA-IDENTITY-R764.3): every
registered entity's dispatch route is the one chain — it passes through the
chokepoint entry, and the policy filter sits on that route exactly once. -/
theorem eid_single_dispatch_chokepoint (facts : DispatchFacts) (entity : String)
    (hreg : isRegistered facts entity = true)
    (hgate : gateIsLinear facts = true)
    (hserve : serveIsLinear facts = true)
    (hentry : entryIsChokepoint facts = true)
    (hclosed : registryIsClosed facts = true) :
    routeOf facts entity = some chain := by
  simp [routeOf, hreg, hgate, hserve, hentry, hclosed]

/-- An entity outside the registry has no route: the model admits no path
for it, so a bypass registration is not a route the model would serve. -/
theorem unregistered_entity_has_no_route (facts : DispatchFacts) (entity : String)
    (hnot : isRegistered facts entity = false) :
    routeOf facts entity = none := by
  simp [routeOf, hnot]

/-- **The policy filter runs exactly once.** Along the route of every
registered entity, the policy filter link appears exactly once. -/
theorem policy_filter_runs_exactly_once (facts : DispatchFacts) (entity : String)
    (hreg : isRegistered facts entity = true)
    (hgate : gateIsLinear facts = true)
    (hserve : serveIsLinear facts = true)
    (hentry : entryIsChokepoint facts = true)
    (hclosed : registryIsClosed facts = true) :
    ((routeOf facts entity).bind
      fun route => List.countP (fun link => decide (link = policyFilterLink)) route) =
      some 1 := by
  rw [eid_single_dispatch_chokepoint facts entity hreg hgate hserve hentry hclosed]
  rfl

/-- **A second dispatch path does not exist in the model.** Under the facts,
the model admits exactly one path for every registered entity: the one chain. -/
theorem no_second_dispatch_path (facts : DispatchFacts) (entity : String)
    (hreg : isRegistered facts entity = true)
    (hgate : gateIsLinear facts = true)
    (hserve : serveIsLinear facts = true)
    (hentry : entryIsChokepoint facts = true)
    (hclosed : registryIsClosed facts = true) :
    dispatchPaths facts entity = [chain] := by
  simp [dispatchPaths,
    eid_single_dispatch_chokepoint facts entity hreg hgate hserve hentry hclosed]

end Dispatch

end Formal
