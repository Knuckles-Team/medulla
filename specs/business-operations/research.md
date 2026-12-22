# Research: business operations rules

## Where the rule kinds are hosted

- Question: which existing authority hosts deterministic business rules, so that a small model reaches them through the query path and no new method is needed?
- Decision: a rule registry of its own, `crates/medulla-numeric-business/src/business/registry.rs::evaluate_rule`, one match arm per rule kind, reached only by the UQL `EVALUATE RULE` stage. The array kernels of `NumericEvaluateOp` take inline arrays, while a rule reads graph nodes and must name their revisions, so the two do not share an op enum. The stage is reachable from natural-language queries because they compile to UQL.
- Alternative refused: one served method per question. It breaks the rule that the graph answers questions and it multiplies wire methods.
- Alternative refused: rules inside the ontology as inference rules. The recurrence, matching and reorder kinds need ordered arithmetic that the entailment engine does not provide.
- Determinism: the caller supplies the as-of time; no rule reads a clock or a random source.

## Review

- Author: the medulla-split spec pass (the crate-split path and readiness edits)
- Reviewer: independent-review-split-A
- R-1: Each class, property, range, reused term and `kg:InventoryLotShape` constraint of the data model matches the module files. Long sentences are split. Closed by: MEDULLA-BUSINESS-OPS-R001.2
## Grounding

- Vocabulary entry: `crates/medulla-graph-schema-sources/src/lib.rs` registers module `business_ops`. Rows MEDULLA-BUSINESS-OPS-R001.1 to MEDULLA-BUSINESS-OPS-R001.10.
- Pack files: `crates/medulla-core/ontology/business_ops-v1.ttl:21` and `crates/medulla-core/ontology/business_ops-v1.shapes.ttl:13`.
- Status machines: `crates/medulla-core/ontology/state-machines-v1.ttl:8575` (`ObligationInstanceMachine`) and `:8906` (`ApprovalRequestMachine`). Rows MEDULLA-BUSINESS-OPS-R001.5, MEDULLA-BUSINESS-OPS-R001.7.
- Query entry: `crates/medulla-h-query/src/query/dispatch.rs:83` (`dispatch_query_family`). Row MEDULLA-BUSINESS-OPS-R002.7.
- Parser: `crates/medulla-uql/src/parser/evaluate.rs:16` (`evaluate_stage`) and `:28` (`evaluate_rule`).
- Executor: `crates/medulla-exec/src/exec/dispatch.rs:166` and `crates/medulla-exec-incremental/src/exec/evaluate_rule.rs` (`apply`), with `:125` (`load_rule`).
- Rule records: `crates/medulla-numeric-business/src/business/rule_spec.rs` (`load`) and `:165` (`parse_parameters`). Row MEDULLA-BUSINESS-OPS-R002.1.
- Registry: `crates/medulla-numeric-business/src/business/registry.rs` (`evaluate_rule`) and `crates/medulla-numeric-business/src/business/mod.rs` (`RULE_REFUSAL_CODES`).
- Kinds: `recurrence.rs:343`, `threshold.rs:244`, `reconcile.rs:473`, `reorder.rs:123` and `phrase_policy.rs:239`, all under `crates/medulla-numeric-business/src/business/`. Rows MEDULLA-BUSINESS-OPS-R002.2 to MEDULLA-BUSINESS-OPS-R002.6.
- Digest queries: `crates/medulla-source-types/src/business_digest.rs:64` and `crates/medulla-h-query/src/query/stored_query.rs:777` (`handle_stored_call`). Rows MEDULLA-BUSINESS-OPS-R003.1, MEDULLA-BUSINESS-OPS-R003.2.
- Read scope: `crates/medulla-server-api-knob-config/src/read_scope.rs` (`scope_view`). Row MEDULLA-BUSINESS-OPS-R003.3.
- Approval gate: `crates/medulla-server-router-arms-request-boundary/src/dispatch/router/sdlc.rs:140`, `crates/medulla-server-router-arms-request-boundary/src/dispatch/router/sdlc/deploy.rs:177` and `crates/medulla-source-types/src/approval_gate.rs:273`. Row MEDULLA-BUSINESS-OPS-R004.
- Cross-repo rows: ARBORA-OPS-R855 consumes MEDULLA-BUSINESS-OPS-R003 through `contracts/arbora-digest-queries.md`. ARBORA-OPS-R977 reads the incident terms of MEDULLA-BUSINESS-OPS-R001.10. MEDULLA-CQ-XSRC-R004, MEDULLA-CQ-XSRC-R005 and MEDULLA-FEDERATED-QUERY-R058 own the retired rows' proofs.
- Rule kinds: `crates/medulla-numeric-business/src/business/rule_spec.rs:42` lists five kinds; none compares stock, offers, targets or consent.
- Rule inputs: `crates/medulla-exec-incremental/src/exec/evaluate_rule.rs:394` (`gather`) maps input rows to one `RuleInputs` arm per kind.
- Terms in place: `crates/medulla-core/ontology/business_ops-v1.ttl` holds products, lots and stock levels; `nutrition-v1.ttl` holds foods, recipes and list items; `supply_chain-v1.ttl:34` holds `:realizedByAsset`.
- Resting energy formula (`MEDULLA-BUSINESS-OPS-R009.2`): Mifflin and others 1990, doi 10.1093/ajcn/51.2.241, 498 healthy adults of 19 to 78 years (read 2026-12-21).
- Protein range (`MEDULLA-BUSINESS-OPS-R009.2`) 1.4 to 2.0 g per kg per day for most exercising people: position stand 2017, doi 10.1186/s12970-017-0177-8 (read 2026-12-21).
- Commercial email rules (`MEDULLA-BUSINESS-OPS-R010.2`): 15 USC 7704 and the compliance guide of the Federal Trade Commission: true headers and subject, advertisement mark, postal address, opt-out that works 30 days, honoured in 10 business days, no exemption for business recipients (read 2026-12-21).
- Call and text rules (`MEDULLA-BUSINESS-OPS-R010.3`): 47 CFR 64.1200 and Federal Register document 2026-21821, effective 2026-11-25: local hours 08:00 to 21:00, registry version of at most 31 days, written policy, written consent for automated marketing, revocation words, 10 business days, one confirmation text in 5 minutes (read 2026-12-21).

## Assumptions

- A-1: A rule never reads a clock or a random source. Status: resolved-by-fact `crates/medulla-numeric-business/tests/business_no_clock.rs:55`. Decision: the caller supplies the as-of time in every evaluation.
- A-2: A stored query runs under the caller's read scope. Status: resolved-by-fact `crates/medulla-server-api-knob-config/src/read_scope.rs:165`. Decision: the digest adds no scope logic of its own.
- A-3: The pack carries no jurisdiction data. Status: decided D-1. Decision: holiday calendars and tax regimes are facts the operator ingests.
- A-4: A rule's configuration lives only in `:ruleParameters`. Status: decided D-2. Decision: the rule digest covers exactly what the engine evaluates.
- A-5: The default fat share of 30 percent and its range of 20 to 35 percent come from no source that this spec read. Status: decided D-9. Decision: they are operator parameters of the rule record and the independent reviewer checks the range before the record ships.
- A-6: Rules for recipients outside the United States were not read. Status: decided D-10. Decision: the rule returns `region_rules_missing`, so nothing goes to such a recipient.

## Gap sweep

- crud: MEDULLA-BUSINESS-OPS-R003.1
- consumers: MEDULLA-BUSINESS-OPS-R003.1
- config: MEDULLA-BUSINESS-OPS-R002.1
- docs: n/a: the spec files and the seam contract document the surface. The engine adds no guide page
- observability: MEDULLA-BUSINESS-OPS-R002.7
- security-privacy: MEDULLA-BUSINESS-OPS-R001.6
- performance: MEDULLA-BUSINESS-OPS-R002.4
- deploy: n/a: the pack and the rule module ship in the engine image. No new service exists
- non-goals: n/a: the engine sends no filing, moves no money and keeps no per-question method

## Contradictions

- same-repo: C-1, C-2, C-3, C-4, C-5, C-6, C-7, C-8, C-9, C-10, C-12, C-13
- cross-repo-index: none found; ARBORA-OPS-R855 and ARBORA-OPS-R977 read what the provider rows state
- constitution: C-11
- ecosystem-boundaries: none found; medulla owns the facts, rules and decisions, and the consumer only reads them
- C-1: MEDULLA-BUSINESS-OPS-R001.1 asks `BusinessProfileShape` for a ceiling and a currency. The shape at `crates/medulla-core/ontology/business_ops-v1.shapes.ttl:13` requires only a label. Resolution: decided D-3.
- C-2: MEDULLA-BUSINESS-OPS-R001.4 puts `:leadTimeDays` on `:Supplier` and lists policy fields. `crates/medulla-core/ontology/business_ops-v1.ttl:357` gives it no domain, and MEDULLA-BUSINESS-OPS-R002.7 moved the fields into rule parameters. Resolution: decided D-3.
- C-3: MEDULLA-BUSINESS-OPS-R001.5 marks `ObligationInstanceMachine` as new, but `crates/medulla-core-lifecycle/src/obligation_machine.rs` exists. Resolution: resolved `crates/medulla-core/ontology/state-machines-v1.ttl:8575` holds its mirror.
- C-4: MEDULLA-BUSINESS-OPS-R001.8 asks the census to reuse a helper of another test. `crates/medulla-core/tests/business_ops_vocab.rs:51` keeps its own helper. Resolution: decided D-3.
- C-5: The caller chains of MEDULLA-BUSINESS-OPS-R002.1 to MEDULLA-BUSINESS-OPS-R002.4 omit the executor stage. `crates/medulla-exec-incremental/src/exec/evaluate_rule.rs` calls `rule_spec::load`. Resolution: resolved `crates/medulla-exec-incremental/src/exec/evaluate_rule.rs` is the stage that MEDULLA-BUSINESS-OPS-R002.7 names.
- C-6: MEDULLA-BUSINESS-OPS-R002.5 names no kind refusal codes, while `crates/medulla-numeric-business/src/business/reorder.rs` raises two. Resolution: resolved the row clauses now name both codes.
- C-7: MEDULLA-BUSINESS-OPS-R002.7 says `Op::Evaluate` answers `EVALUATE_EXECUTOR_UNAVAILABLE`. `crates/medulla-exec/src/exec/dispatch.rs:158` runs it under a feature, and the code holds no such constant. Resolution: decided D-3.
- C-8: MEDULLA-BUSINESS-OPS-R002.9 asks for identical bytes on two architectures. `crates/medulla-numeric-business/tests/business_golden.rs` compares pinned literals on one host. Resolution: decided D-3.
- C-9: MEDULLA-BUSINESS-OPS-R003.3 named the tenant property `_tenant`. `crates/medulla-server-api-knob-config/src/read_scope.rs` sets `TENANT_KEY` to `tenant`. Resolution: resolved the row text now names `tenant`.
- C-10: MEDULLA-BUSINESS-OPS-R004 reads the rule tenant stamp, while `crates/medulla-source-types/src/approval_gate.rs:180` reads `tenant_id`, not `TENANT_KEY`. The handler also refuses `TENANT_SCOPE_REQUIRED`. Resolution: decided D-3.
- C-12: MEDULLA-BUSINESS-OPS-R003.1 and MEDULLA-BUSINESS-OPS-R003.2 run through a stored call with no budget. `run_uql` passes `None` to `handle_uql` (`crates/medulla-h-query/src/query/stored_query.rs:647`), so no row, visit or cost ceiling meters the digest. Resolution: decided D-6.
- C-13: The digest definitions enter through `StoredQueryPut`, which is not atomic. It writes the version node and then the head node, with no transaction or lock (`crates/medulla-h-query/src/query/stored_query.rs:435`). A crash between the writes leaves a version without a head. A call without a version then refuses `STORED_QUERY_NOT_FOUND`, and a second put refuses `STORED_QUERY_IMMUTABLE`. Resolution: decided D-6.
- C-11: Constitution article R-III asks each row for a latency budget, a memory budget and a benchmark. No row of this spec states them. Resolution: decided D-4.

## Decisions

- D-1: The pack carries no jurisdiction data (plan.md Decisions).
- D-2: A rule's configuration lives only in `:ruleParameters` of its `:RuleSpec` node (plan.md Decisions).
- D-3: Each row keeps its specified target. Its clauses state the current code. A gap between them stays on the row, and the row is not delivered until the code meets the target.
- D-4: This readiness pass adds no budget numbers, because no benchmark measures them yet. The next change to a row's code adds its budgets and names its benchmark.
- D-6: The stored-query capability owns both gaps, not this spec. MEDULLA-FEDERATED-QUERY-R708.3 wires the put and the call, and MEDULLA-FEDERATED-QUERY-R708.2 owns the call behaviour. This spec records the gaps and binds no row to a fix. The owner of that row receives the report. The failure-mode matrix names them as gaps, not as covered.
- D-5: The rollup MEDULLA-BUSINESS-OPS-R003 lists its children as its dependencies. Its former prerequisites stay on MEDULLA-BUSINESS-OPS-R003.1.
- D-7: Each judgement is a rule kind of the existing `EVALUATE RULE` stage, so no served method is added.
- D-8: `:StockItem` extends `:InventoryLot`, because the lot already holds quantity, unit, status and supplier.
- D-9: Nutrition constants are parameters of a rule record with citations. The person's entered target in the training system stays the authority, and the rule only proposes.
- D-10: Outreach rules ship for one region. A new region is a new reviewed rule record and no code change.
- D-11: The engine never sends. The host checks eligibility again at dispatch.
- D-12: Gap sweep of this extension: crud: `MEDULLA-BUSINESS-OPS-R007.1`; consumers: `MEDULLA-BUSINESS-OPS-R008.1`; config: `MEDULLA-BUSINESS-OPS-R009.2`; docs: n/a: the rule records carry their citations; observability: `MEDULLA-BUSINESS-OPS-R010.6`; security-privacy: `MEDULLA-BUSINESS-OPS-R009.5`; performance: `MEDULLA-BUSINESS-OPS-R009.3`; deploy: n/a: the pack ships in the engine image; non-goals: n/a: the engine places no order, sends no message and gives no medical advice.
- D-13: A provider price needs a date on which its terms were read. Without it the price serves one answer (`MEDULLA-BUSINESS-OPS-R008.9`) and is never stored (`MEDULLA-BUSINESS-OPS-R008.8`).
- D-14: Design of `MEDULLA-BUSINESS-OPS-R008.9`. The stage reads stored rows by node id only (`crates/medulla-exec-incremental/src/exec/evaluate_rule.rs:400`), so request values need their own clause. A stored row with a short life was rejected, because it would reach the log and the history.

## Alternatives

- One served method per question. Rejected: the graph answers questions, and each method adds a wire variant.
- Rules as ontology inference rules. Rejected: recurrence, matching and reorder need ordered integer arithmetic.
- Rule kinds inside the numeric kernel op. Rejected: those kernels take arrays, while a rule reads graph nodes and their revisions.
- A claim-marker word list. Rejected: a missed claim is a compliance risk, so every sentence counts as a claim.
- A diff engine for the change digest. Rejected: the transaction-time read already returns the prior value.
- A nutrition or deal service outside the engine. Rejected: the engine owns the arithmetic and the facts already live there.
- A language model for the unit conversion. Rejected: a wrong conversion looks like a covered line.
- A name match as a product join. Rejected: it merges two different foods without a trace.
- Automatic removal of old suppressions. Rejected: the law sets no end for an email opt-out, and a wrong send cannot be undone.

## Review

- Author: spec-readiness author agent MBO
- Reviewer: spec-readiness reviewer agent MBO-R
- R-1: The stored-call budget gap stood only in notes outside this spec. The matrix called it n/a without naming it. `run_uql` passes no budget (`stored_query.rs:647`). Closed by: decided D-6
- R-2: The non-atomic put gap stood only in notes outside this spec, and the matrix cited MEDULLA-BUSINESS-OPS-R003.1 as covering it. `handle_stored_put` writes two nodes with no transaction (`stored_query.rs:435`). Closed by: decided D-6
- R-3: MEDULLA-BUSINESS-OPS-R002.7 said `RuleResult::canonical_json` prints a library value. The code renders its own `BTreeMap` writer (`registry.rs:114`). Closed by: MEDULLA-BUSINESS-OPS-R002.7
- R-4: MEDULLA-BUSINESS-OPS-R002.7 named a serialization library in prose. Closed by: MEDULLA-BUSINESS-OPS-R002.7
- R-5: MEDULLA-BUSINESS-OPS-R002.2 named a third-party registry body in prose. The row now names the standard zone name. Closed by: MEDULLA-BUSINESS-OPS-R002.2
- R-6: MEDULLA-BUSINESS-OPS-R001.2 cited `schema_sources.rs:1595`, which is the `nutrition` entry. The `business_ops` entry sits at `:1776`. Closed by: MEDULLA-BUSINESS-OPS-R001.2
- R-7: C-4 cited `business_ops_vocab.rs:604`, which is the census test. The own `declared_classes` helper sits at `:51`. Closed by: MEDULLA-BUSINESS-OPS-R001.8
- R-8: The bare pipes of the MEDULLA-BUSINESS-OPS-R002.7 caller chain became commas and `or`. The chain still ends in exactly one kind function, as on main. Closed by: MEDULLA-BUSINESS-OPS-R002.7
- R-9: Code truth sampled for 12 rows and every Refuses code. `STORED_QUERY_*`, `QUERY_UNSCOPABLE`, `APPROVAL_GATE_INVALID`, `TENANT_SCOPE_REQUIRED` and every `RULE_REFUSAL_CODES` entry are real. Closed by: MEDULLA-BUSINESS-OPS-R004
- Digest changed-in-a-window (R003.2) selects by the node `type` property, not a `label` column: the SQL `nodes` table's columns are the property keys nodes carry, and no node carries `label`. The window reads the node `tx_from`. Open question: which component writes a node's `tx_from`. Stamping the engine clock on every served node write at the R078 chokepoint was tried and withdrawn: the stamp differs on every attempt, so an idempotent replay and an identical sealed-record rewrite became conflicts, and a caller-recorded `tx_from` was overwritten.
