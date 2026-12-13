/-
 GENERATED FILE - DO NOT EDIT.

 Committed identity cells and dispatch facts (MEDULLA-IDENTITY-R764).
 Emitted by scripts/export_identity_models.py from the current Rust source
 and pinned by content hash in formal/identity-manifest.json. The hand-written
 models live in models/identity_isolation.lean, models/identity_policy.lean
 and models/identity_dispatch.lean.

 Every committed cell is checked in-file: the policy cells against the typed
 decision cascade, the isolation cells against the secured-read filter, the
 write cells against the write rule, and the dispatch facts against the
 chokepoint invariants.
-/

import models.identity_isolation
import models.identity_policy
import models.identity_dispatch

namespace Formal

namespace Cases

open Isolation Dispatch

/-- One committed policy cell: a (principal, tenant, scopes,
method) case with the typed decision the model must produce. -/
structure PolicyCell where
  principal : String
  tenant : String
  scopes : List String
  method : String
  action : String
  mutates : Bool
  expected : Policy.Decision

def policyCells : List PolicyCell :=
  [
  { principal := "agent:cell-writer", tenant := "tenant:alpha", scopes := ["*"],
    method := "ClaimNext", action := "node:write", mutates := true,
    expected := .allow .globalScope },
  { principal := "agent:cell-reader", tenant := "tenant:beta", scopes := ["node:write"],
    method := "ClaimNext", action := "node:write", mutates := true,
    expected := .allow .exactScope },
  { principal := "service:formal-check", tenant := "tenant:alpha", scopes := ["node:read"],
    method := "ClaimNext", action := "node:write", mutates := true,
    expected := .deny .writeNotHeld },
  { principal := "agent:cell-writer", tenant := "tenant:beta", scopes := ["graph:*"],
    method := "ClaimNext", action := "node:write", mutates := true,
    expected := .deny .writeNotHeld },
  { principal := "agent:cell-reader", tenant := "tenant:alpha", scopes := ["memory:*"],
    method := "ClaimNext", action := "node:write", mutates := true,
    expected := .deny .writeNotHeld },
  { principal := "service:formal-check", tenant := "tenant:beta", scopes := ["kg:admin"],
    method := "ClaimNext", action := "node:write", mutates := true,
    expected := .allow .adminAggregate },
  { principal := "agent:cell-writer", tenant := "tenant:alpha", scopes := ["kg:write"],
    method := "ClaimNext", action := "node:write", mutates := true,
    expected := .allow .writeAggregate },
  { principal := "agent:cell-reader", tenant := "tenant:beta", scopes := ["kg:read"],
    method := "ClaimNext", action := "node:write", mutates := true,
    expected := .deny .writeNotHeld },
  { principal := "service:formal-check", tenant := "tenant:alpha", scopes := [],
    method := "ClaimNext", action := "node:write", mutates := true,
    expected := .deny .writeNotHeld },
  { principal := "agent:cell-writer", tenant := "tenant:beta", scopes := ["*"],
    method := "NodeBody", action := "node:read", mutates := false,
    expected := .allow .globalScope },
  { principal := "agent:cell-reader", tenant := "tenant:alpha", scopes := ["node:write"],
    method := "NodeBody", action := "node:read", mutates := false,
    expected := .deny .readNotHeld },
  { principal := "service:formal-check", tenant := "tenant:beta", scopes := ["node:read"],
    method := "NodeBody", action := "node:read", mutates := false,
    expected := .allow .exactScope },
  { principal := "agent:cell-writer", tenant := "tenant:alpha", scopes := ["graph:*"],
    method := "NodeBody", action := "node:read", mutates := false,
    expected := .deny .readNotHeld },
  { principal := "agent:cell-reader", tenant := "tenant:beta", scopes := ["memory:*"],
    method := "NodeBody", action := "node:read", mutates := false,
    expected := .deny .readNotHeld },
  { principal := "service:formal-check", tenant := "tenant:alpha", scopes := ["kg:admin"],
    method := "NodeBody", action := "node:read", mutates := false,
    expected := .allow .adminAggregate },
  { principal := "agent:cell-writer", tenant := "tenant:beta", scopes := ["kg:write"],
    method := "NodeBody", action := "node:read", mutates := false,
    expected := .allow .readAggregate },
  { principal := "agent:cell-reader", tenant := "tenant:alpha", scopes := ["kg:read"],
    method := "NodeBody", action := "node:read", mutates := false,
    expected := .allow .readAggregate },
  { principal := "service:formal-check", tenant := "tenant:beta", scopes := [],
    method := "NodeBody", action := "node:read", mutates := false,
    expected := .deny .readNotHeld },
  { principal := "agent:cell-writer", tenant := "tenant:alpha", scopes := ["*"],
    method := "CreateGraph", action := "graph:admin", mutates := true,
    expected := .allow .globalScope },
  { principal := "agent:cell-reader", tenant := "tenant:beta", scopes := ["node:write"],
    method := "CreateGraph", action := "graph:admin", mutates := true,
    expected := .deny .adminOnlyAction },
  { principal := "service:formal-check", tenant := "tenant:alpha", scopes := ["node:read"],
    method := "CreateGraph", action := "graph:admin", mutates := true,
    expected := .deny .adminOnlyAction },
  { principal := "agent:cell-writer", tenant := "tenant:beta", scopes := ["graph:*"],
    method := "CreateGraph", action := "graph:admin", mutates := true,
    expected := .allow .wildcardDomain },
  { principal := "agent:cell-reader", tenant := "tenant:alpha", scopes := ["memory:*"],
    method := "CreateGraph", action := "graph:admin", mutates := true,
    expected := .deny .adminOnlyAction },
  { principal := "service:formal-check", tenant := "tenant:beta", scopes := ["kg:admin"],
    method := "CreateGraph", action := "graph:admin", mutates := true,
    expected := .allow .adminAggregate },
  { principal := "agent:cell-writer", tenant := "tenant:alpha", scopes := ["kg:write"],
    method := "CreateGraph", action := "graph:admin", mutates := true,
    expected := .deny .adminOnlyAction },
  { principal := "agent:cell-reader", tenant := "tenant:beta", scopes := ["kg:read"],
    method := "CreateGraph", action := "graph:admin", mutates := true,
    expected := .deny .adminOnlyAction },
  { principal := "service:formal-check", tenant := "tenant:alpha", scopes := [],
    method := "CreateGraph", action := "graph:admin", mutates := true,
    expected := .deny .adminOnlyAction },
  { principal := "agent:cell-writer", tenant := "tenant:beta", scopes := ["*"],
    method := "Reshard", action := "admin:cluster", mutates := true,
    expected := .allow .globalScope },
  { principal := "agent:cell-reader", tenant := "tenant:alpha", scopes := ["node:write"],
    method := "Reshard", action := "admin:cluster", mutates := true,
    expected := .deny .adminOnlyAction },
  { principal := "service:formal-check", tenant := "tenant:beta", scopes := ["node:read"],
    method := "Reshard", action := "admin:cluster", mutates := true,
    expected := .deny .adminOnlyAction },
  { principal := "agent:cell-writer", tenant := "tenant:alpha", scopes := ["graph:*"],
    method := "Reshard", action := "admin:cluster", mutates := true,
    expected := .deny .adminOnlyAction },
  { principal := "agent:cell-reader", tenant := "tenant:beta", scopes := ["memory:*"],
    method := "Reshard", action := "admin:cluster", mutates := true,
    expected := .deny .adminOnlyAction },
  { principal := "service:formal-check", tenant := "tenant:alpha", scopes := ["kg:admin"],
    method := "Reshard", action := "admin:cluster", mutates := true,
    expected := .allow .adminAggregate },
  { principal := "agent:cell-writer", tenant := "tenant:beta", scopes := ["kg:write"],
    method := "Reshard", action := "admin:cluster", mutates := true,
    expected := .deny .adminOnlyAction },
  { principal := "agent:cell-reader", tenant := "tenant:alpha", scopes := ["kg:read"],
    method := "Reshard", action := "admin:cluster", mutates := true,
    expected := .deny .adminOnlyAction },
  { principal := "service:formal-check", tenant := "tenant:beta", scopes := [],
    method := "Reshard", action := "admin:cluster", mutates := true,
    expected := .deny .adminOnlyAction },
  { principal := "agent:cell-writer", tenant := "tenant:alpha", scopes := ["*"],
    method := "AuditVerify", action := "security:audit", mutates := false,
    expected := .allow .globalScope },
  { principal := "agent:cell-reader", tenant := "tenant:beta", scopes := ["node:write"],
    method := "AuditVerify", action := "security:audit", mutates := false,
    expected := .deny .adminOnlyAction },
  { principal := "service:formal-check", tenant := "tenant:alpha", scopes := ["node:read"],
    method := "AuditVerify", action := "security:audit", mutates := false,
    expected := .deny .adminOnlyAction },
  { principal := "agent:cell-writer", tenant := "tenant:beta", scopes := ["graph:*"],
    method := "AuditVerify", action := "security:audit", mutates := false,
    expected := .deny .adminOnlyAction },
  { principal := "agent:cell-reader", tenant := "tenant:alpha", scopes := ["memory:*"],
    method := "AuditVerify", action := "security:audit", mutates := false,
    expected := .deny .adminOnlyAction },
  { principal := "service:formal-check", tenant := "tenant:beta", scopes := ["kg:admin"],
    method := "AuditVerify", action := "security:audit", mutates := false,
    expected := .allow .adminAggregate },
  { principal := "agent:cell-writer", tenant := "tenant:alpha", scopes := ["kg:write"],
    method := "AuditVerify", action := "security:audit", mutates := false,
    expected := .deny .adminOnlyAction },
  { principal := "agent:cell-reader", tenant := "tenant:beta", scopes := ["kg:read"],
    method := "AuditVerify", action := "security:audit", mutates := false,
    expected := .deny .adminOnlyAction },
  { principal := "service:formal-check", tenant := "tenant:alpha", scopes := [],
    method := "AuditVerify", action := "security:audit", mutates := false,
    expected := .deny .adminOnlyAction },
  { principal := "agent:cell-writer", tenant := "tenant:beta", scopes := ["*"],
    method := "Introspect", action := "observe:read", mutates := false,
    expected := .allow .globalScope },
  { principal := "agent:cell-reader", tenant := "tenant:alpha", scopes := ["node:write"],
    method := "Introspect", action := "observe:read", mutates := false,
    expected := .deny .adminOnlyAction },
  { principal := "service:formal-check", tenant := "tenant:beta", scopes := ["node:read"],
    method := "Introspect", action := "observe:read", mutates := false,
    expected := .deny .adminOnlyAction },
  { principal := "agent:cell-writer", tenant := "tenant:alpha", scopes := ["graph:*"],
    method := "Introspect", action := "observe:read", mutates := false,
    expected := .deny .adminOnlyAction },
  { principal := "agent:cell-reader", tenant := "tenant:beta", scopes := ["memory:*"],
    method := "Introspect", action := "observe:read", mutates := false,
    expected := .deny .adminOnlyAction },
  { principal := "service:formal-check", tenant := "tenant:alpha", scopes := ["kg:admin"],
    method := "Introspect", action := "observe:read", mutates := false,
    expected := .allow .adminAggregate },
  { principal := "agent:cell-writer", tenant := "tenant:beta", scopes := ["kg:write"],
    method := "Introspect", action := "observe:read", mutates := false,
    expected := .deny .adminOnlyAction },
  { principal := "agent:cell-reader", tenant := "tenant:alpha", scopes := ["kg:read"],
    method := "Introspect", action := "observe:read", mutates := false,
    expected := .deny .adminOnlyAction },
  { principal := "service:formal-check", tenant := "tenant:beta", scopes := [],
    method := "Introspect", action := "observe:read", mutates := false,
    expected := .deny .adminOnlyAction },
  { principal := "agent:cell-writer", tenant := "tenant:alpha", scopes := ["*"],
    method := "GoalControl", action := "runs:control", mutates := true,
    expected := .allow .globalScope },
  { principal := "agent:cell-reader", tenant := "tenant:beta", scopes := ["node:write"],
    method := "GoalControl", action := "runs:control", mutates := true,
    expected := .deny .adminOnlyAction },
  { principal := "service:formal-check", tenant := "tenant:alpha", scopes := ["node:read"],
    method := "GoalControl", action := "runs:control", mutates := true,
    expected := .deny .adminOnlyAction },
  { principal := "agent:cell-writer", tenant := "tenant:beta", scopes := ["graph:*"],
    method := "GoalControl", action := "runs:control", mutates := true,
    expected := .deny .adminOnlyAction },
  { principal := "agent:cell-reader", tenant := "tenant:alpha", scopes := ["memory:*"],
    method := "GoalControl", action := "runs:control", mutates := true,
    expected := .deny .adminOnlyAction },
  { principal := "service:formal-check", tenant := "tenant:beta", scopes := ["kg:admin"],
    method := "GoalControl", action := "runs:control", mutates := true,
    expected := .allow .adminAggregate },
  { principal := "agent:cell-writer", tenant := "tenant:alpha", scopes := ["kg:write"],
    method := "GoalControl", action := "runs:control", mutates := true,
    expected := .deny .adminOnlyAction },
  { principal := "agent:cell-reader", tenant := "tenant:beta", scopes := ["kg:read"],
    method := "GoalControl", action := "runs:control", mutates := true,
    expected := .deny .adminOnlyAction },
  { principal := "service:formal-check", tenant := "tenant:alpha", scopes := [],
    method := "GoalControl", action := "runs:control", mutates := true,
    expected := .deny .adminOnlyAction },
  { principal := "agent:cell-writer", tenant := "tenant:beta", scopes := ["*"],
    method := "SyntheticSharedWrite", action := "ns:shared:write", mutates := true,
    expected := .allow .globalScope },
  { principal := "agent:cell-reader", tenant := "tenant:alpha", scopes := ["node:write"],
    method := "SyntheticSharedWrite", action := "ns:shared:write", mutates := true,
    expected := .deny .adminOnlyAction },
  { principal := "service:formal-check", tenant := "tenant:beta", scopes := ["node:read"],
    method := "SyntheticSharedWrite", action := "ns:shared:write", mutates := true,
    expected := .deny .adminOnlyAction },
  { principal := "agent:cell-writer", tenant := "tenant:alpha", scopes := ["graph:*"],
    method := "SyntheticSharedWrite", action := "ns:shared:write", mutates := true,
    expected := .deny .adminOnlyAction },
  { principal := "agent:cell-reader", tenant := "tenant:beta", scopes := ["memory:*"],
    method := "SyntheticSharedWrite", action := "ns:shared:write", mutates := true,
    expected := .deny .adminOnlyAction },
  { principal := "service:formal-check", tenant := "tenant:alpha", scopes := ["kg:admin"],
    method := "SyntheticSharedWrite", action := "ns:shared:write", mutates := true,
    expected := .allow .adminAggregate },
  { principal := "agent:cell-writer", tenant := "tenant:beta", scopes := ["kg:write"],
    method := "SyntheticSharedWrite", action := "ns:shared:write", mutates := true,
    expected := .deny .adminOnlyAction },
  { principal := "agent:cell-reader", tenant := "tenant:alpha", scopes := ["kg:read"],
    method := "SyntheticSharedWrite", action := "ns:shared:write", mutates := true,
    expected := .deny .adminOnlyAction },
  { principal := "service:formal-check", tenant := "tenant:beta", scopes := [],
    method := "SyntheticSharedWrite", action := "ns:shared:write", mutates := true,
    expected := .deny .adminOnlyAction }
  ]

theorem committed_policy_cells_agree :
    policyCells.all fun cell =>
      decide (Policy.decide cell.scopes cell.action cell.mutates = cell.expected) = true := by
  decide

/-- One committed isolation cell: a tenant tree, a reader and
a store, with the visible set the secured read must yield. -/
structure IsolationCell where
  name : String
  links : List (String × String)
  shared : List String
  reader : String
  held : List String
  store : List Node
  expected_visible : List String

def cellTree (cell : IsolationCell) : TenantTree :=
  { links := cell.links, shared := cell.shared }

def isolationCells : List IsolationCell :=
  [
  { name := "private-read",
    links := [],
    shared := [],
    reader := "acme",
    held := [],
    store := [
               { id := "own", graph := "tenant__acme", marking := none },
               { id := "commons", graph := "__commons__", marking := none },
               { id := "foreign", graph := "tenant__other", marking := none } ],
    expected_visible := ["own", "commons"] },
  { name := "shared-ancestor-read",
    links := [("acme", "root")],
    shared := ["root"],
    reader := "acme",
    held := [],
    store := [
               { id := "own", graph := "tenant__acme", marking := none },
               { id := "ancestor", graph := "tenant__root", marking := none },
               { id := "commons", graph := "__commons__", marking := none },
               { id := "foreign", graph := "tenant__other", marking := none } ],
    expected_visible := ["own", "ancestor", "commons"] },
  { name := "unshared-ancestor-read",
    links := [("acme", "root")],
    shared := [],
    reader := "acme",
    held := [],
    store := [
               { id := "own", graph := "tenant__acme", marking := none },
               { id := "ancestor", graph := "tenant__root", marking := none },
               { id := "commons", graph := "__commons__", marking := none },
               { id := "foreign", graph := "tenant__other", marking := none } ],
    expected_visible := ["own", "commons"] },
  { name := "multi-level-share",
    links := [("a", "b"), ("b", "c")],
    shared := ["b"],
    reader := "a",
    held := [],
    store := [
               { id := "own", graph := "tenant__a", marking := none },
               { id := "mid", graph := "tenant__b", marking := none },
               { id := "far", graph := "tenant__c", marking := none },
               { id := "commons", graph := "__commons__", marking := none },
               { id := "foreign", graph := "tenant__other", marking := none } ],
    expected_visible := ["own", "mid", "commons"] },
  { name := "marking-filter",
    links := [],
    shared := [],
    reader := "acme",
    held := ["secret"],
    store := [
               { id := "plain", graph := "tenant__acme", marking := none },
               { id := "held", graph := "tenant__acme", marking := some "secret" },
               { id := "unheld", graph := "tenant__acme", marking := some "other" },
               { id := "commons", graph := "__commons__", marking := none } ],
    expected_visible := ["plain", "held", "commons"] }
  ]

theorem committed_isolation_cells_agree :
    isolationCells.all fun cell =>
      decide (
        (visible (cellTree cell) cell.held cell.store cell.reader).map Node.id
          = cell.expected_visible) = true := by
  decide

/-- One committed write cell (model-only: the write rule is
prose in tenancy.rs (accessible_graphs doc), not a function). -/
structure WriteCell where
  name : String
  writer : String
  node : Node
  expected_appended : Bool

def writeCells : List WriteCell :=
  [
  { name := "write-lands-own-graph", writer := "acme",
    node := { id := "n", graph := "tenant__acme", marking := none },
    expected_appended := true },
  { name := "write-refuses-foreign-graph", writer := "acme",
    node := { id := "n", graph := "tenant__other", marking := none },
    expected_appended := false }
  ]

theorem committed_write_cells_agree :
    writeCells.all fun cell =>
      decide ((applyWrite [] cell.writer cell.node).map Node.id =
        (if cell.expected_appended then [cell.node.id] else [])) = true := by
  decide

/-- The committed dispatch facts, extracted from the source by
scripts/export_identity_models.py. -/
def dispatchFacts : DispatchFacts :=
  { gateLinks := [
                 { fn := "dispatch_inner", defs := 1, calls := 1 },
                 { fn := "dispatch_preamble_checks", defs := 1, calls := 1 },
                 { fn := "check_scope_and_admin_authority", defs := 1, calls := 1 },
                 { fn := "ledger_allows", defs := 1, calls := 1 }
  ]
  , serveLinks := [
                  { fn := "dispatch_admitted_request", defs := 1, calls := 1 },
                  { fn := "dispatch_request_method", defs := 1, calls := 1 },
                  { fn := "dispatch_request_method_inner", defs := 1, calls := 1 },
                  { fn := "method_handler_registry", defs := 1, calls := 1 }
  ]
  , entryCallers := ["dispatch_with_context"]
  , registrations := ["service_control", "source_ingest", "telemetry", "incident", "quality", "sdlc", "resource_cost", "graph_lifecycle", "agent_library", "decision_plane", "cluster_admin", "graph_translated", "channels", "identity_access", "compute_media", "transactions", "stores", "sql_source", "streaming", "governed_stream_write", "change_envelope", "method_scoped_graph", "sparql_http_update"]
  , registrationsOutsideRegistry := [] }

theorem dispatch_facts_gate_is_linear : gateIsLinear dispatchFacts = true := by decide
theorem dispatch_facts_serve_is_linear : serveIsLinear dispatchFacts = true := by decide
theorem dispatch_facts_entry_is_chokepoint : entryIsChokepoint dispatchFacts = true := by decide
theorem dispatch_facts_registry_is_closed : registryIsClosed dispatchFacts = true := by decide

theorem eid_single_dispatch_chokepoint_committed (entity : String)
    (hreg : isRegistered dispatchFacts entity = true) :
    routeOf dispatchFacts entity = some chain :=
  eid_single_dispatch_chokepoint dispatchFacts entity hreg
    dispatch_facts_gate_is_linear dispatch_facts_serve_is_linear
    dispatch_facts_entry_is_chokepoint dispatch_facts_registry_is_closed

/-- One committed served-admission fact: the one served-method
    admission chain is defined exactly once, every typed
    method-gate decision call site sits inside the chain, and
    the admission token is minted only by the chain. -/
structure ServedAdmissionFacts where
  fn : String
  defs : Nat
  decisionCallers : List String
  tokenMintSites : Nat

def servedAdmissionFacts : ServedAdmissionFacts :=
  { fn := "admit_served_method", defs := 1,
    decisionCallers := ["admit_served_method"], tokenMintSites := 1 }

theorem served_admission_chain_is_one :
    servedAdmissionFacts.defs = 1 ∧
    servedAdmissionFacts.decisionCallers = ["admit_served_method"] ∧
    servedAdmissionFacts.tokenMintSites = 1 := by
  decide

end Cases

end Formal
