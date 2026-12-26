# MEDULLA-SRC-AUTH — Implementation plan

Governing spec: [spec.md](spec.md). Rows: [requirements.md](requirements.md).

## Summary

A connected source can say which concept it maps and that an operator approved the mapping, but nothing says which of several candidate sources should answer. This plan adds the `vg:SourceAuthority` vocabulary and shapes, the operator-only approval path, the authority-aware extension of `medulla_virtual_graph::source_selection`, the typed abstentions, the audit and the first served caller `Method::SourceCoverage`. It reuses the governed-change ledger, `GraphSchema.AttachApproved`, the owner-scoped foreign catalog and `AccelerationPolicy`; it adds no planner and no second catalog.

## Technical Context

- **Language/Version**: Rust 2021 edition on the pinned toolchain; Python 3.14 (floor 3.12) for served tests.
- **Primary Dependencies**: `medulla-virtual-graph`, `medulla-graph-core`, `medulla-shacl`, `medulla-identity-types`, `medulla-federation`, `medulla-handler-sparql`, `medulla-handler-admin`, `medulla-handler-graph`.
- **Storage**: Schema sources in the graph's composed schema; trust marks as node properties; no new store.
- **Testing**: Rust unit tests in `crates/medulla-virtual-graph/src/source_selection/tests.rs`, SHACL fixtures in `crates/medulla-shacl/tests/source_authority_shapes.rs`, served Python tests under `tests/federated/`.
- **Target Platform**: Linux x86_64 and aarch64 hosts.
- **Project Type**: Library crates and a server handler crate.
- **Performance Goals**: Selection is a bounded hop search; `source_coverage.hop_budget` caps it at 8 hops and `source_coverage.max_classes` at 512 classes.
- **Constraints**: Read-only method; tenant scoping before any verdict; no connector self-claim; no name-order tie-break.
- **Scale/Scope**: 55 leaf rows over 5 user stories.

## Constitution Check

- **R-I. The engine is native Rust and the only fact store**: pass. Every row lands in a Rust crate and the engine schema sources.
- **R-II. Every wait has a deadline**: pass. Selection is a bounded search with no wait.
- **R-III. Every row sets budgets and names a benchmark**: pass. The two `source_coverage` knobs bound the served read.
- **R-IV. Crates are small, layered and cut over hard**: pass. Rows name post-split crates; the handler lives in `medulla-handler-sparql` beside the other foreign-source handlers and calls no sibling handler crate.
- **Organization standards**: pass. Rows follow the spec standard and ecosystem boundaries.

## Project Structure

```text
crates/medulla-core/ontology/virtual_graph-v1.ttl           existing: authority, role and trust terms
crates/medulla-core/ontology/virtual_graph-v1.shapes.ttl    existing: SourceAuthorityShape
crates/medulla-virtual-graph/src/source_selection.rs        existing: selection, premises, audit builder
crates/medulla-virtual-graph/src/source_selection/live.rs   existing: schema-source reader
crates/medulla-virtual-graph/src/source_selection/trust.rs  existing: trust mark policy
crates/medulla-identity-relations/src/authority_audit.rs        existing: AuthorityAudit, SourceRole, NotUsedReason
crates/medulla-graph-schema-sources/src/lib.rs       existing: attach check for approval claims
crates/medulla-harness-records/src/governed_change.rs        existing: source-authority kind
crates/medulla-handler-admin-schema/src/graph_schema/approved.rs         existing: AttachApproved
crates/medulla-federation-foreign-sources/src/federation.rs                 existing: ConnectedSources added here
crates/medulla-handler-query-sql/src/query/source_coverage.rs              new: SourceCoverage handler
crates/medulla-types/src/source_coverage.rs                 new: request and reply types
crates/medulla-handler-graph-operations/src/graph_ops/gateway_graph.rs       existing: trust mark stamp added here
crates/medulla-handler-graph-operations/src/graph_ops/policy_source.rs       new: PolicySourceBind handler
crates/medulla-method-contract/src/policy_source.rs                   new: PolicySourceBinding
tests/federated/                                            new: served Python tests
```

## Phase 0: Research

The unknowns are decided in [research.md](research.md): where authority comes from (the typed contract), where served SourceCoverage lives, what the native graph is (the individual `vg:NativeGraph`), and where the served sync proof runs and how an approver finds the queue.

## Phase 1: Design

Design answers:

- **Owner.** Medulla. Selection lives in `crates/medulla-virtual-graph` (`source_selection`), shapes in `medulla-shacl`, approval in `medulla-handler-admin`, the served `Method::SourceCoverage` in `medulla-handler-sparql`. Connector self-claims and operator interfaces belong to their owners.
- **Cohesion.** One `vg:SourceAuthority` vocabulary, one origin-approved ranking inside the existing selection, one audit; no second planner and no second catalog.
- **Dependency direction.** Handlers point down to `medulla-virtual-graph`, `medulla-graph-core` and `medulla-shacl`; the selection crate does not depend on a handler or a sibling handler crate.
- **Interface depth.** One new served method, `SourceCoverage`; roles, trust marks and sync reuse `GraphSchema.AttachApproved`, `AddNode` and `SourceSync` rather than adding methods.
- **Special cases.** None per source. Ties abstain with a typed reason and never fall back to name order; a class without an approved row abstains.
- **State.** Authority rows, trust marks and `vg:SyncState` are graph facts written in the same batch as the change they describe; the selection itself keeps no state between calls.
- **Environment.** Limits are named knobs (`source_coverage.hop_budget`, `source_coverage.max_classes`) with defaults and bounds; no environment variable is read.

```
question (classes only, e.g. :Incident, :Service)
   |  Arbora intent tool -> Medulla method (read-only)
   v
medulla_virtual_graph::source_selection::select_sources   (hop search + subclass entailment)
   |  per class/facet ranks origin-approved vg:SourceAuthority declarations   <-- NEW
   |     candidate = authority row approved by origin (D3), matching class/facet/scope
   |  order: facet > class > superclass, scope, rank        (D4)
   |  then validate winner's mapping approval, caller connection, contract and freshness (D5)
   |     unavailable winner abstains; another source may answer only with explicit allowFallback
   v
SelectionVerdict per class/facet: Covered{winner, alternates} | Abstained{typed reason} | Uncovered | Disconnected
   |  each with Premise::Authority / Tiebreak / Rejected
   v
federated planner (R073 operation-bound ForeignSourceSpec, R046/R069 pushdown, residual filter kept)
   v  fetch at query time over MCP / A2A / API / GraphQL / virtual-graph
answer rows + provenance (source, record id, as-of) + "sources used and why" (from the premises)
```

| Component | Repository, module |
|---|---|
| Vocabulary and shapes | Medulla, `crates/medulla-core/ontology/virtual_graph-v1.ttl`, `virtual_graph-v1.shapes.ttl` (loaded as the core sources `virtual-graph` and `virtual-graph-shapes` by `crates/medulla-graph-schema-sources/src/lib.rs`) |
| Authority-aware selection, abstention and audit types | Medulla, `crates/medulla-virtual-graph/src/source_selection.rs` and `source_selection/live.rs` (extend; no new planner) |
| Approval of authority | Medulla, governed-change ledger `crates/medulla-harness-records/src/governed_change.rs` plus `GraphSchema.AttachApproved` (`crates/medulla-handler-admin-schema/src/graph_schema/approved.rs`) |
| Registered, connected source lookup | Medulla, owner-scoped foreign catalog (`MEDULLA-FEDERATED-QUERY-R013`), variants in `crates/medulla-query-types/src/wire_query_modalities.rs` |
| Printing the audit block | Arbora (cross-repo row) |

### What R072/R073 already read (D2, CONFIRMED)

I opened `crates/medulla-virtual-graph/src/source_selection.rs` (384 lines) and the federated rows.

- `select_sources(fixture, roots, hop_budget)` returns one `CoverageResult` per class: `Covered { class, mapping_name, path, premises }`, `Uncovered`, `Disconnected`. The `Premise` enum has `Label`, `Relation`, `Subclass`, `Mapping { served_class, mapping_name }`, `SourceGeneration { source, generation }`. Nothing authority-like: no rank, scope, freshness, connection-state or approval-origin.
- The input is `CoverageFixture`, whose `mappings` field is `BTreeMap<String, (mapping name, source, generation)>` keyed by class and filled by `with_mapping` through `insert`. **Two sources mapping one class silently overwrite each other: the last insert wins.** The module doc says the live ontology and mapping catalog search is "a later child". So R072 today has no tie-breaking and no live read; the fixture is the whole implementation (`R072.1` only).
- `MEDULLA-FEDERATED-QUERY-R072` text: for each class "Medulla names the approved virtual mapping that serves it, or the class itself as uncovered" (singular mapping). `R073.1` added `ForeignSourceSpec::{Api, Mcp, A2a, GraphQl}` with `ForeignOperationCapabilities` (`wire_query_modalities.rs` lines 324 to 485); an unbound or ungranted spec refuses with a typed error. `R013`: foreign sources are keyed by owning tenant and actor, and resolving outside the registering principal is `ACCESS_DENIED`.
- Therefore: the foreign catalog row says **what a source can do and who may use it**; the mapping says **what it maps**; nothing says **which of several candidates should answer**. This spec adds only that.

### Vocabulary

All terms go in `crates/medulla-core/ontology/virtual_graph-v1.ttl` (namespace `vg:`); shapes in `virtual_graph-v1.shapes.ttl`. Names for the first five match `MEDULLA-CQ-XSRC-R001.1`.

| Term | Kind, domain, range | Meaning |
|---|---|---|
| `vg:SourceAuthority` | class | One statement: this connected source answers this concept. |
| `vg:authoritativeSource` | object, `vg:SourceAuthority` to `vg:SourceConnection`, exactly 1 | The source. |
| `vg:authorityFor` | object, to `owl:Class`, exactly 1 | The concept (class). |
| `vg:authorityFacet` | object, to `rdf:Property`, 0..1 | When present, the row governs only this property of the class (D1). |
| `vg:authorityRank` | datatype, `xsd:positiveInteger`, exactly 1 | 1 is most authoritative. |
| `vg:authorityMapping` | object, to `vg:VirtualMapping`, exactly 1 | The approved mapping that serves the row. The row has no effect while the mapping is unapproved. |
| `vg:scopeTenant` | datatype `xsd:string`, 0..1 | Applies to this tenant only; absent means every tenant of the graph. |
| `vg:scopePartition` | datatype `xsd:string`, 0..1, form `<discoveredField>=<value>` | Applies to one partition of the source (for example `env=prod`). Pushed as a key filter only if the source declares the capability; the local residual filter always runs (R073). |
| `vg:freshnessMaxAgeSeconds` | datatype `xsd:nonNegativeInteger`, 0..1 | The answer must be no older than this. Absent means live read required. Checked against the source watermark of `MEDULLA-UNIFIED-DATA-PLANE-R038.1`. |
| `vg:authorityContract` | datatype `xsd:string`, exactly 1, in `"mcp" "a2a" "api" "graphql" "virtual-graph"` | The access contract the row's fetch uses. Must agree with the connection's `vg:sourceKind`: api to `api`, mcp to `mcp`, a2a to `a2a`, graphql to `graphql`, sql, iceberg, warehouse, sparql to `virtual-graph`. |
| `vg:materialisation` | datatype `xsd:string`, 0..1, in `"virtual" "accelerated"`, default virtual | Whether the engine may serve from a copy. |
| `vg:materialisationReason` | datatype `xsd:string`, required when `accelerated` | Why a copy is justified (for example "source rate limit"). |
| `vg:allowFallback` | datatype `xsd:boolean`, 0..1, default false | Whether the next rank may answer when this one cannot (D5). |
| `vg:foreignSourceName` | datatype `xsd:string`, `vg:SourceConnection`, 0..1 | The key of the source in the owner-scoped foreign catalog. The only link from the ontology to the connected-source registry. It carries no credential (the existing `vg:EndpointRefShape` is `sh:closed`; this property sits on the connection, not on the endpoint). |
| `vg:approved` | existing; domain widened to `vg:VirtualMapping` or `vg:SourceAuthority` | Same flag, same meaning, now also on an authority row. Its trust rule is D3. |

### SHACL (in `virtual_graph-v1.shapes.ttl`, Core plus aggregate-free `sh:sparql` with the `OPTIONAL ... FILTER(!BOUND)` form, as the file header requires)

`vg:SourceAuthorityShape`, `sh:targetClass vg:SourceAuthority`:
1. `authoritativeSource`, `authorityFor`, `authorityMapping`: `minCount 1`, `maxCount 1`, `sh:nodeKind sh:IRI`; `authoritativeSource` also `sh:class vg:SourceConnection`.
2. `authorityRank`: exactly 1, `xsd:positiveInteger`.
3. `authorityContract`: exactly 1, `sh:in` the five values.
4. `sh:sparql`: the mapping's contract belongs to the named source (`authorityMapping` then `mapsContract` then `contractSource` equals `authoritativeSource`).
5. `sh:sparql`: `vg:mapsOntologyClass` of the mapping equals `authorityFor` (an authority needs a mapping of that exact class; subclasses inherit by entailment at plan time, D4).
6. `sh:sparql`: if `authorityFacet` is present, some `PredicateFieldPair` of the mapping has `vg:predicate` equal to it. A facet row cannot govern a property the mapping does not project.
7. `sh:sparql`: `authorityContract` agrees with the connection's `sourceKind` (table above).
8. `sh:sparql`: `materialisation "accelerated"` requires `materialisationReason` and `freshnessMaxAgeSeconds` (a watermark bound; mirrors `AccelerationPolicy` refusing a missing watermark); and the connection must declare capability `copy`.
9. `sh:sparql`: no two rows share (`authorityFor`, `authorityFacet` or none, `scopeTenant` or none, `scopePartition` or none, `authorityRank`) with different sources: an equal-rank tie inside one graph is refused at attach. (Ties that only appear after composing several schema sources are caught at plan time, D4.)
10. `vg:approved`: `maxCount 1`, `xsd:boolean`.

`vg:SourceConnectionShape` gains `vg:foreignSourceName` (`maxCount 1`, string).

### Wiring

- **Read path:** `medulla_virtual_graph::source_selection` holds `AuthorityRow` (parsed from the composed graph schema sources: `GraphSchemaSources` in `crates/medulla-graph-schema-sources/src/lib.rs`). It also gains a `ConnectedSources` view built from the owner-scoped foreign catalog of the calling tenant and actor. `select_sources` takes both. The fixture type stays for unit tests; the live read is the "later child" the module doc names, and it is where this spec plugs in.
- **Connected check:** a row is *connected* when its connection's `vg:foreignSourceName` resolves in the caller's catalog scope (R013) to a spec whose kind matches `vg:authorityContract` (R073 variants `Api`, `Mcp`, `A2a`, `GraphQl`; the existing SQL, Iceberg, Spark and SPARQL source kinds map to `virtual-graph`). A name that exists only under another principal counts as unconnected for this caller, with the R013 refusal kept for execution.
- **Scopes:** only existing scopes: `kg:read` style read scope of the select method; `governance:propose` for proposing. One new approver scope, `governance:approve-source-authority`, is a BLOCKED dependency below (owner: engine identity, `MEDULLA-IDENTITY-R004` generated scope registry; it cannot be hand-added).
- **Approval path:** `GOVERNED_KINDS` in `crates/medulla-harness-records/src/governed_change.rs` holds one kind. A second kind `governed.source-authority` (proposer `governance:propose`, approver `governance:approve-source-authority`, two-person rule already built in) is the approval record. `GraphSchema.AttachApproved` (`crates/medulla-handler-admin-schema/src/graph_schema/approved.rs`) currently renders repair shapes only (`render_repair_shapes`, error "needs a repair operation"); it gains a second candidate type "authority" whose candidate bytes are the authority Turtle and whose digest the approval lease binds (`verify_schema_approval` already binds kind, target and `candidate_digest`).
- **Pack entry:** a connector pack's ontology section is bounded Turtle (`MEDULLA-TYPED-PACKS-R033`), SHACL cross-validated (`R035`), and attaches as a `pack:<connector>` schema source (`SchemaSourceOrigin::Pack`, `schema_sources.rs` line 410). A new attach-time check refuses `vg:approved true` inside a `Pack` or `Ingestion` origin source (D3).

### Decisions

**D1. Per class or per facet: DECIDED, class-level with an optional facet override.**
Reasoning: the mapping (`vg:VirtualMapping`) is one class bound to one entity with many predicate-field pairs, and R072 selects per class. A purely class-level authority covers the common case ("ServiceNow for `:Incident`") and keeps the tie-break simple. But the competency specs need facets: `MEDULLA-CQ-XSRC-R003.1` assumes them and its `spec.md` leaves the choice open; host identity comes from a CMDB while host temperature comes from a hardware-management connector, and both describe `:Host`. A facet-only model would force one row per property for every class (the exit gate has dozens of properties). Decision: the default row has no `vg:authorityFacet` and governs the whole class; a row with `vg:authorityFacet` overrides it for that one property, and SHACL item 6 forces the facet to be projected by the mapping. Alternative rejected: facet-only (verbose, no gain); class-only (cannot express the host case, would force splitting `:Host` into artificial subclasses).

**D3. Who may assert authority: DECIDED, operator approval only; connectors propose.**
Rules:
1. A `vg:SourceAuthority` declaration is eligible for ranking only if its schema source origin is `Operator`, `Admin`, or `Approved` (the last needs `approval_lease_id`, `schema_sources.rs` line 415). Serving through the winning declaration additionally requires its `vg:authorityMapping` to be approved under the same origin rule. An unapproved mapping or unconnected source does not remove an approved authority declaration before ranking: D5 returns the typed refusal or permits only its explicitly declared fallback. The boolean `vg:approved` in the data is **not** trusted alone: `Pack` and `Ingestion` origin sources are refused if they contain `vg:approved true`, and the planner derives approval from the origin, not the flag. The flag stays as the human-readable marker and the shape-level mirror.
2. A connector pack (typed pack, `pack:<connector>` source) may ship classes, a `vg:SourceConnection`, a `vg:MetadataContract` and **proposed** mappings and authority rows. A proposal is inert: it appears in the "unapproved candidates" list of an answer but never selects.
3. Approval is the governed two-person change `governed.source-authority`: proposer needs `governance:propose`, approver `governance:approve-source-authority`, different identities, bound to the exact candidate digest. The result attaches through `AttachApproved`. This reuses the mechanism that already guards schema repair, not a new one.
Reasoning: authority decides which system's data the platform treats as truth and who is blamed for a wrong answer; a connector claiming authority over itself is a conflict of interest and a supply-chain risk (a malicious or buggy pack could displace a trusted source). Alternative: allow pack self-claim at the lowest rank only. Rejected: rank 1 is "lowest" lexically and the default for a concept with no other claim, so self-claim still wins by default.

**D4. Tie-breaking when two sources claim one concept: DECIDED, total order, no name-order fallback.**
For a question class `C` (and facet `p` when the question reads `p`), candidate rows are origin-approved authority declarations (D3) whose scope matches the caller and question, and whose `authorityFor` is `C` or an entailed superclass of `C` (subclass entailment of R072; the `MEDULLA-CQ-XSRC-R001.3` rule). Mapping approval, caller connection, contract compatibility and freshness are checked after ranking in D5; they must not pre-filter candidates and silently promote an alternate. Pack and ingestion proposals remain excluded from ranking. Order:
1. Facet row for `p` beats class row.
2. Row on `C` itself beats a row on the nearest superclass beats a farther superclass (the more specific declaration overrides).
3. A row with matching `scopeTenant` beats unscoped; a matching `scopePartition` beats unpartitioned.
4. Lower `authorityRank` wins.
5. Still equal and different sources: **no pick**. Verdict `Abstained::Ambiguous { rows }` listing both rows. A tie within one graph is already refused by SHACL item 9; this branch covers ties created by composing two schema sources.
Losers are kept as ordered `alternates`. Alternates never answer unless the winner's row sets `vg:allowFallback true` and the winner abstains (D5).
For comparison, R072 today picks the last inserted mapping; this order replaces that.

**D5. Unconnected authority: DECIDED, typed abstention by default, declared fallback only.**
The winner is checked in order: its mapping is approved (else `UnapprovedMapping`), connected for the caller (else `Unconnected`), contract kind matches the registered spec (else `ContractMismatch`), fresh enough (else `Stale`). A stale accelerated copy falls back to a live read if the contract allows, as `AccelerationPolicy::resolve_mode` already does. Otherwise it abstains `Stale`. On any failure, the next ordered alternate is tried when the failing row has `allowFallback true`, and the premise records `FallbackFrom { row, reason }`. Otherwise the verdict is `Abstained { reason, source, concept }`. The engine never silently substitutes another source or another class (R072 already refuses the class substitution). Typed reasons: `Unconnected`, `UnapprovedMapping`, `Stale`, `ContractMismatch`, `Ambiguous`, plus the existing `Uncovered` and `Disconnected`. `MEDULLA-CQ-XSRC-R006.3` consumes these as its `abstentions` variants (it lists Unconnected, Uncovered, Disconnected and UnapprovedMapping; this spec adds `Stale`, `ContractMismatch` and `Ambiguous`).
No authority row at all for a class: if exactly one approved mapping covers it, serve it and mark the premise `Implicit` (keeps R072 behaviour); if more than one approved mapping covers it, `Abstained::Ambiguous` (this removes the silent overwrite).

**D6. Materialisation: DECIDED, virtual default.** `vg:materialisation` absent or `virtual` means fetch at query time. `accelerated` is allowed only with a reason, a freshness bound and the source `copy` capability. Execution of the copy is `MEDULLA-UNIFIED-DATA-PLANE-R038` and is not re-specified.

### Audit trail: "sources used and why"

`Premise` variants in `source_selection.rs`: `Authority { row, source, class, facet, rank, scope, origin, generation }`, `Tiebreak { winner, loser, rule }` (rule is one of the D4 steps), `Rejected { row, reason }`, `FallbackFrom { row, reason }`, `Implicit { mapping }`. The answer's provenance block is a list built from the verdicts, one entry per class or facet:

```
sources_used: [{ concept, facet?, source, contract, rank, scope, freshness_seen, freshness_required,
                 mode: live|accelerated, why: [premises as text] }]
not_used:     [{ concept, source, reason: Unconnected|UnapprovedMapping|Stale|ContractMismatch|Ambiguous|Proposed }]
```

The type is `AuthorityAudit` in `crates/medulla-identity-relations/src/authority_audit.rs` (so it appears in the contract schema); Arbora renders it. It is computed from premises, never separately, so it cannot disagree with the selection.

### Worked example

Question: "Which open incidents touch services that a customer contract depends on?" Classes: `:Incident`, `:Service`, `:CustomerContract`.

Rows (approved): `A1`: ServiceNow, `:Incident`, rank 1, contract `api`, freshness 300 s. `A2`: PagerDuty, `:Incident`, rank 2, `allowFallback` on A1. `A3`: uptime source, `:Service`, rank 1, contract `mcp`. `A4`: ERP, `:CustomerContract`, rank 1, contract `mcp`. A pack-supplied Jira row for `:Incident`, rank 1, is **proposed** only.

Trace: R072 hop search links the three classes. `:Incident`: candidates A1 and A2 (Jira proposal excluded, listed as `Proposed`). Step 4 picks A1. A2 is an alternate. A1 is connected (the catalog has `Api` spec `servicenow` for this tenant), fresh watermark 40 s old, so `Covered`. The planner emits a query that names classes only:

```sparql
SELECT ?incident ?service ?contract WHERE {
  ?incident a :Incident ; :affects ?service .
  ?contract a :CustomerContract ; :coversService ?service .
}
```

R073 fetches each class from its source at query time with the local residual filter. If the ServiceNow spec is not registered for this caller: A1 fails `Unconnected`, A1 has `allowFallback`, so A2 answers and the audit shows `FallbackFrom { A1, Unconnected }`; if A1 lacked `allowFallback` the answer carries `Abstained { Unconnected, servicenow, :Incident }` while `:Service` and `:CustomerContract` still report. Swapping A1 and A2 ranks changes `sources_used` with the query text unchanged (the equal-query-text criterion).

### Out of scope

Executing the fetch, pushdown and the copy pipeline (R073, R046, R069, R038); entity resolution across sources (`MEDULLA-UNIFIED-DATA-PLANE-R030`); the served intent tool and its rendering (Arbora); pack import validation rules; writing back to a source; automatic learning of authority from observed accuracy (a later proposal path through the same approval).

### Blocked dependencies

- BLOCKED: scope `governance:approve-source-authority` and kind `governed.source-authority`. Owner: Medulla engine identity (`MEDULLA-IDENTITY-R004` generated scope registry, scopes are generated from capability declarations, not hand-added). Child `MEDULLA-SRC-AUTH-R003.1` declares it; `R003.3` onward wait on it.
- BLOCKED: the live ontology and mapping-catalog search of `MEDULLA-FEDERATED-QUERY-R072` (a later child, not in the repository). `R004.1` supplies the authority-aware slice against the fixture; the live read child `R004.5` is the join point and is owned by `federated-query-and-reasoning`.

### Source trust role (R010)

Data flow: served `Method::SourceCoverage` → `crates/medulla-handler-query-sql/src/query/source_coverage.rs::handle_source_coverage` → `select_sources_with` (`crates/medulla-virtual-graph/src/source_selection.rs`) → `RoleOrder` → verdict, premises and audit.

Types: `SourceRole`, `NotUsedReason::RoleInsufficient` in `crates/medulla-identity-relations/src/authority_audit.rs`, and `Premise::Role`. Attach point: candidate ordering in `Candidate::key`. Failure behavior: an inspiration-only source abstains for a current-state question.

Decision: store the role on the connection and order by it before rank, so one declaration governs every mapped class. Rejected alternative: encode the role as a low rank number, because rank is per class and cannot express trust.

Cross-repository: Arbora prints the role in the "sources used and why" block (`ARBORA-FLEET-R052.3`).

### Untrusted taint mark (R011)

Data flow: a run writes content → `Method::AddNode` → `crates/medulla-handler-graph-gateway/src/graph_ops/gateway.rs::try_handle_gateway` → `stamp_trust_mark_if_applicable` (new, `gateway_graph.rs`) → `mark_for_origin` (`crates/medulla-virtual-graph/src/source_selection/trust.rs`) → `vg:trustMark` stored → a read returns the mark with its rule and generation.

Types: `TrustMark{trusted, untrusted}`, `vg:trustMark`, `:markedBy`, `:markedAtGeneration`. Failure: a downgrade without approval returns `TRUST_MARK_DOWNGRADE_REFUSED`.

Reuses: `SourceRole` of `MEDULLA-SRC-AUTH-R010` as an input to the default rule. New: the gateway stamp, the propagation rule and the downgrade refusal.

Decision: the mark is a stored fact with inheritance. Rejected alternative: a per-run flag in the harness, because it is lost when content is stored and read back by another run.

Cross-repository: the harness carries the mark through context assembly and decides nothing about it; Medulla only stores and returns it.

### Two-way sync with a federated secondary (R012)

The graph is the one system of record; this is the one-engine rule applied to sync. A `vg:SourceAuthority` row may name a connected source as `federated_secondary` for a class, with a direction and a conflict rule. `SourceSync` reads the secondary through the pack-source foreign read of `MEDULLA-FEDERATED-QUERY-R722.10`; the engine opens no URL. `reconcile` compares three digests per record: the last synced digest from `vg:SyncState`, the graph digest and the source digest.

| Graph changed | Source changed | Action |
|---|---|---|
| no | no | `Unchanged` |
| no | yes | `ApplyInbound` in the sync `MutationBatch` |
| yes | no | `ProposeOutbound` through `Decide` `ConnectorWriteBack` and the queue of `MEDULLA-DECISION-ENGINE-R615` |
| yes | yes | `Conflict`; `system_of_record_wins` also proposes the graph value, `hold_for_review` proposes nothing |

Sync state lives as `vg:SyncState` graph facts in the same batch as the inbound change, so no second database exists. The engine never writes to a source: arbora approves a proposal (`ARBORA-OPS-R865`) and the connector sink executes the released change set (`SCION-GOVERNED-WRITEBACK-R006`). Format adapters implement `SyncAdapter`: processes (`MEDULLA-CQ-ORCH-R703.2`), architecture models (`MEDULLA-CQ-ORCH-R705.7`) and open metadata (`MEDULLA-TYPED-PACKS-R110.5`). Call path: `Method::SourceSync` → `crates/medulla-handler-graph-gateway/src/graph_ops/source_sync.rs::handle_source_sync` → `reconcile` (`crates/medulla-virtual-graph/src/source_sync.rs`) → one `MutationBatch` and the queued proposals.

Proof level (R012.9): the served sync needs a host-driven foreign read, which only the in-crate `Harness` of `crates/medulla-handler-admin-source-tests/src/connector_pack_served/source_sync.rs` completes. So the hot-path journey is an L3 test there, and no Python fixture duplicates it.

### Write target and precedence profile (R014)

The ontology holds roles and one ordered profile. A pack states the role its system plays. The import derives the rank, and an operator approves. The coverage read answers the read source and the write target from one candidate order. `write_target` is a pure function beside `select_declared`, with two call sites: the served handler in `source_coverage.rs` and the unit tests in `source_selection/tests.rs`.

| State of the head source | Read | Write |
|---|---|---|
| Configured and reachable | head | head |
| Configured and unreachable | typed refusal at the call | typed refusal at the call |
| Not configured, fallback allowed | next rank with `FallbackFrom` | next rank with `fallback_from` |
| Not configured, no fallback | `Abstained` | `WRITE_TARGET_UNCONFIGURED` |

## Phase 2: Task approach

`tasks.md` has one task per leaf row. Order: vocabulary and shapes (R001, R002), the approval path (R003), selection and its order (R004 to R006, R008), the audit (R007), roles and trust marks (R010, R011), then the served method and its journeys (R004.6.1, R009.4). Rows on different files run in parallel.

## Complexity Tracking

none

## Build contract

- `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --check` pass for every touched crate.
- The architecture, complexity and duplication gates of `.config/pre-commit.yaml` pass with no baseline entry and no suppression.
- A public item in `medulla-virtual-graph` has a non-test caller under a handler or server crate; `Method::SourceCoverage` is the first.
- The handler adds no dependency on a sibling handler crate.
- Spec rows pass `spec-standard`, `plan-conformance` and `spec-decomposition` with zero findings.

## Production caller chain

- `Method::SourceCoverage` (new) → `crates/medulla-server-graph/src/dispatch/graph_pipeline/pipeline.rs:338` → `medulla_handler_sparql::foreign_source_handlers::try_handle` (`crates/medulla-handler-sparql/src/foreign_source_handlers.rs:30`) → `source_coverage::handle` → `fixture_from_schema_sources` (`crates/medulla-virtual-graph/src/source_selection/live.rs:198`) → `select_sources_with` (`source_selection.rs:596`) → `audit_from` (line 1190).
- `Method::GraphSchema` with `AttachApproved` → `crates/medulla-handler-admin-schema/src/graph_schema/approved.rs::handle_gateway` → `admit` → `verify_schema_approval` (`crates/medulla-catalog-schema-types/src/graph_schema/approval.rs:93`).
- `Method::AddNode` → `crates/medulla-handler-graph-gateway/src/graph_ops/gateway.rs::try_handle_gateway` → trust mark stamp (new).
- Obsolete path to delete: the silent overwrite of a second mapping on one class, already replaced by a list in `CoverageFixture`.

The write target of `MEDULLA-SRC-AUTH-R014` uses the served coverage chain. Its production consumer is the host door that admits a connector write.

## Cross-repo seams

- Sources used and why block: `MEDULLA-SRC-AUTH-R007.4` provides, `ARBORA-FLEET-R052.3` consumes. Contract: [arbora-sources-used-block.md](contracts/arbora-sources-used-block.md).
- Policy source binding after human review: `MEDULLA-SRC-AUTH-R801` provides, `ARBORA-OPS-R050.2.1` consumes. Contract: [arbora-policy-source-bind.md](contracts/arbora-policy-source-bind.md).
- Connector data locations: `SCION-CONNECTOR-CONTROL-R916.3` provides the `sc:DataLocation` individuals and `PIPE-GATES-R014.7` requires them; `MEDULLA-SRC-AUTH-R013` consumes them. Contract: [scion-data-locations.md](contracts/scion-data-locations.md).

Served SourceCoverage (R004.6, R004.6.1): `crates/medulla-handler-query-sql/src/query/source_coverage.rs::handle_source_coverage` validates the request against the registry knobs `source_coverage.hop_budget` and `source_coverage.max_classes`, builds the fixture with `fixture_from_schema_sources`, takes the approved names from `connected_sources_from_turtle`, builds `ConnectedSources::from_registry` from `ForeignSourceCatalog::registry_for`, marks every authority-row source outside the view unconnected, runs `select_sources_with` and builds the reply with `audit_from`. The wire types are in `crates/medulla-identity-relations/src/source_coverage.rs`. The served tests are `crates/medulla-server-served-tests/src/tests/foreign_tenancy.rs` (L2) and `tests/federated/test_source_coverage_served.py` (L3).
