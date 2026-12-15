import Lean

/-!
# Tenant non-interference — MEDULLA-IDENTITY-R764.1

`eid/tenant_non_interference`: a tenant's operations never observe or alter
another tenant's state.

This file mirrors `crates/medulla-identity-core-types-relations/src/tenancy.rs`
(MEDULLA-IDENTITY-R610), the tenant-scope interface the row names as data:

* `tenant_graph` / `COMMONS_GRAPH` — the `tenant__` graph prefix and the
  commons graph every tenant reads last.
* `TenantTree::link` — a parent link that closes a cycle is refused
  (`TENANT_PARENT_CYCLE`), and a tenant cannot be its own parent; the model's
  `linkOutcome` refuses both, exactly the engine's two refusals, which share
  the one code.
* `TenantTree::share` — sharing is private by default; `accessibleGraphs`
  returns the own graph, then each sharing ancestor's graph nearest first,
  then the commons.
* `secured_read` — a read filters nodes by the reader's accessible graphs and
  held markings.
* The write rule the module states in prose — "Union read: the tenant graph
  stays the only write target" — is `applyWrite`: a write lands only in the
  writer's own graph.

The non-interference theorem is stated over ANY tenant tree, store and node:
a write into the writer's own graph leaves another tenant's visible set
unchanged unless the writer's graph is in that tenant's accessible set —
which only an explicit `share` plus a parent link can put there. Sharing is a
declared access, never interference; the theorem makes the escape hatch an
explicit hypothesis instead of hiding it. The read side: a read never returns
a node whose graph the reader cannot access, so a tenant's read never returns
another tenant's state unless that tenant declared its graph accessible.

Identifier validation (`TenantId::new`) is outside the model: the model's
universe is validated identifiers only (the committed cells use valid ones,
and the Rust binding test replays the invalid ones through the real
constructor). The ancestor walk is fuel-bounded by the link count: the engine
walks until the parent map runs out, which terminates precisely because `link`
refuses every cycle, so an accepted tree's chain is simple and ends within
`links.length` steps.

Lean core only (no mathlib). No `sorry`, `admit`, `native_decide` or `axiom`.
-/

namespace Formal

namespace Isolation

/-- The commons graph every tenant reads last (`tenancy.rs::COMMONS_GRAPH`). -/
def commonsGraph : String := "__commons__"

/-- The graph a tenant owns (`tenancy.rs::tenant_graph`, prefix `tenant__`). -/
def tenantGraph (tenant : String) : String := "tenant__" ++ tenant

/-- Parent links and which tenants share their graph with descendants
(`tenancy.rs::TenantTree`). The engine keeps a `BTreeMap<TenantId, TenantId>`
(one parent per tenant) plus a `BTreeSet` of sharers; the model keeps the
links as a list and folds them in order, so the last accepted link for a
child wins — the engine's `BTreeMap::insert` overwrite semantics. -/
structure TenantTree where
  links : List (String × String)
  shared : List String

/-- The parent of a tenant, if a link names one (`TenantTree` parents map).
The engine's `BTreeMap::insert` overwrites, so the LAST accepted link for a
child wins; the model folds the links in order and keeps the last match. -/
def parentOf (tree : TenantTree) (tenant : String) : Option String :=
  tree.links.foldl
    (fun acc edge =>
      match edge with
      | (child, parent) => if child == tenant then some parent else acc)
    none

/-- Ancestors, nearest first (`TenantTree::ancestors`), fuel-bounded: the
engine walks the parent map until it runs out, which terminates because
`link` refuses every cycle; fuel = the link count bounds any simple chain. -/
def ancestorsAux (tree : TenantTree) (tenant : String) (fuel : Nat) : List String :=
  match fuel with
  | 0 => []
  | fuel + 1 =>
    match parentOf tree tenant with
    | none => []
    | some parent => parent :: ancestorsAux tree parent fuel

/-- The ancestors of a tenant: the fuel-bounded walk over the whole link set. -/
def ancestors (tree : TenantTree) (tenant : String) : List String :=
  ancestorsAux tree tenant tree.links.length

/-- Does the parent chain from `cursor` reach `target`? (`TenantTree::link`'s
cycle walk: it follows the parent map looking for the link's own tenant.) -/
def reachesAux (tree : TenantTree) (target : String) (cursor : String) (fuel : Nat) : Bool :=
  match fuel with
  | 0 => false
  | fuel + 1 =>
    match parentOf tree cursor with
    | none => false
    | some next => next == target || reachesAux tree target next fuel

/-- Whether a link would close a cycle (`TenantTree::link`'s walk). -/
def closesCycle (tree : TenantTree) (tenant parent : String) : Bool :=
  reachesAux tree tenant parent tree.links.length

/-- The outcome of registering a parent link. `TenantParent::new` refuses a
self-parent and `TenantTree::link` refuses a cycle-closing link; both refusals
are `TenancyError::ParentCycle` (the one code `TENANT_PARENT_CYCLE`), so the
model has one refusal outcome. -/
inductive LinkOutcome where
  | accepted
  | refusedCycle
  deriving DecidableEq, BEq, Repr

/-- `TenantParent::new` + `TenantTree::link`: self-parent refused, cycle
refused, anything else accepted. -/
def linkOutcome (tree : TenantTree) (tenant parent : String) : LinkOutcome :=
  if tenant == parent || closesCycle tree tenant parent then
    .refusedCycle
  else
    .accepted

/-- A tenant cannot be its own parent (`TenantParent::new`). -/
theorem self_parent_is_refused (tree : TenantTree) (tenant : String) :
    linkOutcome tree tenant tenant = .refusedCycle := by
  simp [linkOutcome]

/-- A link that closes a cycle is refused (`TenantTree::link`). -/
theorem cycle_link_is_refused (tree : TenantTree) (tenant parent : String)
    (hcycle : closesCycle tree tenant parent = true) :
    linkOutcome tree tenant parent = .refusedCycle := by
  simp [linkOutcome, hcycle]

/-- The graphs one tenant may read, in precedence order
(`TenantTree::accessible_graphs`): own graph, then each sharing ancestor's
graph nearest first, then the commons. -/
def accessibleGraphs (tree : TenantTree) (tenant : String) : List String :=
  [tenantGraph tenant]
    ++ ((ancestors tree tenant).filter fun ancestor =>
      decide (ancestor ∈ tree.shared)).map tenantGraph
    ++ [commonsGraph]

/-- A node as a secured read sees it (`tenancy.rs::SecuredNode`). -/
structure Node where
  id : String
  graph : String
  marking : Option String

/-- The stored state a read filters: the model's tenant-keyed store. -/
abbrev Store := List Node

/-- The marking filter of `secured_read`: an unmarked node needs no marking;
a marked one needs the marking. -/
def markingHeld (held : List String) (marking : Option String) : Bool :=
  match marking with
  | none => true
  | some m => decide (m ∈ held)

/-- The graph filter of `secured_read`: the graph is in the reader's
accessible set. -/
def graphAccessible (tree : TenantTree) (tenant : String) (graph : String) : Bool :=
  if graph ∈ accessibleGraphs tree tenant then true else false

/-- One `secured_read` filter step: graph and marking. -/
def nodeVisible (tree : TenantTree) (held : List String) (node : Node) (tenant : String) : Bool :=
  graphAccessible tree tenant node.graph && markingHeld held node.marking

/-- `secured_read`'s visible set (`tenancy.rs::secured_read`, filter half). -/
def visible (tree : TenantTree) (held : List String) (store : Store) (tenant : String) :
    Store :=
  store.filter fun node => nodeVisible tree held node tenant

/-- The write rule: "Union read: the tenant graph stays the only write target"
(`accessible_graphs` doc comment). A write lands only in the writer's own
graph; a write naming any other graph changes nothing. -/
def applyWrite (store : Store) (tenant : String) (node : Node) : Store :=
  if node.graph = tenantGraph tenant then store ++ [node] else store

/-! ## The theorems -/

/-- A write naming the writer's own graph lands. -/
theorem applyWrite_lands_in_own_graph (store : Store) (tenant : String) (node : Node)
    (h : node.graph = tenantGraph tenant) :
    applyWrite store tenant node = store ++ [node] := by
  simp [applyWrite, h]

/-- A write naming any other graph changes nothing. -/
theorem applyWrite_refuses_foreign_graph (store : Store) (tenant : String) (node : Node)
    (h : node.graph ≠ tenantGraph tenant) :
    applyWrite store tenant node = store := by
  simp only [applyWrite]
  split
  · exact absurd ‹node.graph = tenantGraph tenant› h
  · rfl

/-- A graph outside the reader's accessible set is not accessible. -/
theorem graphAccessible_eq_false_of_not_mem (tree : TenantTree) (tenant graph : String)
    (h : graph ∉ accessibleGraphs tree tenant) :
    graphAccessible tree tenant graph = false := by
  simp only [graphAccessible]
  split
  · exact absurd ‹graph ∈ accessibleGraphs tree tenant› h
  · rfl

/-- Accessibility reads back out of the Bool filter. -/
theorem mem_of_graphAccessible (tree : TenantTree) (tenant graph : String)
    (h : graphAccessible tree tenant graph = true) :
    graph ∈ accessibleGraphs tree tenant := by
  simp only [graphAccessible] at h
  split at h
  · exact ‹graph ∈ accessibleGraphs tree tenant›
  · exact absurd h (by decide)

/-- **No read returns another tenant's state.** Every node a read returns
lives in a graph the reader can access (`secured_read`'s graph filter). -/
theorem read_returns_only_accessible_graphs (tree : TenantTree) (held : List String)
    (store : Store) (tenant : String) :
    ∀ node ∈ visible tree held store tenant,
      node.graph ∈ accessibleGraphs tree tenant := by
  intro node hnode
  simp only [visible] at hnode
  have hvis : nodeVisible tree held node tenant = true := (List.mem_filter.mp hnode).2
  simp only [nodeVisible] at hvis
  rw [Bool.and_eq_true] at hvis
  exact mem_of_graphAccessible tree tenant node.graph hvis.1

/-- **No read returns a foreign tenant's graph.** If a tenant's own graph is
not in the reader's accessible set, no node the read returns names it. -/
theorem read_never_returns_foreign_graph (tree : TenantTree) (held : List String)
    (store : Store) (reader foreign : String)
    (hforeign : tenantGraph foreign ∉ accessibleGraphs tree reader) :
    ∀ node ∈ visible tree held store reader, node.graph ≠ tenantGraph foreign := by
  intro node hnode hgraph
  have hmem : node.graph ∈ accessibleGraphs tree reader :=
    read_returns_only_accessible_graphs tree held store reader node hnode
  rw [hgraph] at hmem
  exact hforeign hmem

/-- **`eid/tenant_non_interference`** (MEDULLA-IDENTITY-R764.1): for any two
tenants, no operation of one alters the other's observables unless the
operated-on graph is declared accessible to the other. A write into the
writer's own graph leaves another tenant's visible set unchanged unless that
tenant's accessible set contains the writer's graph — which only an explicit
`share` plus a parent link can put there. -/
theorem eid_tenant_non_interference (tree : TenantTree) (actor reader : String)
    (store : Store) (node : Node) (held : List String)
    (hown : node.graph = tenantGraph actor)
    (hforeign : tenantGraph actor ∉ accessibleGraphs tree reader) :
    visible tree held (applyWrite store actor node) reader = visible tree held store reader := by
  have hwrite : applyWrite store actor node = store ++ [node] := by
    simp [applyWrite, hown]
  have hnode : nodeVisible tree held node reader = false := by
    simp only [nodeVisible]
    have hga : graphAccessible tree reader node.graph = false :=
      graphAccessible_eq_false_of_not_mem tree reader node.graph (by
        rw [hown]
        exact hforeign)
    simp [hga]
  simp only [visible, hwrite, List.filter_append]
  simp [hnode]

end Isolation

end Formal
