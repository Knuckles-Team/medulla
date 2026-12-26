# decision-engine — Research

## Decision: Medulla owns the embedding set in prepare

**Decision.** Medulla owns the embedding set built in source-ingest `prepare` (`MEDULLA-DECISION-ENGINE-R079.6`) and builds it now; the connector column-profile row is filed in the connector SDK repository.



## Improvement loops (R653)

- **One loop is two instances.** The loop state is an instance of the existing loop chart. The lease, gaps,
  offers, beacons, ledger, patterns, gain comparisons and transition history are one `LoopView` held by
  an instance of the one-state `loop_record` chart, written by one `write` self-loop. The loop chart is not
  widened, so its own tests and its reuse stay valid. Every op answers the `LoopView`.
- **Claim creates.** `LoopOp` has no create op, so the first `Claim` of an unknown loop creates it from the
  `objective_digest` and `priority` it carries. Later claims ignore both.
- **Release keeps the epoch.** A release fires `lease_lost` (running to orphaned) and ends the lease at the
  release time. The epoch stays so the next claim raises it. A holder acts only while the loop is in an active
  state, so a released epoch is fenced even though it still matches.
- **Expiry reclaim** fires `lease_lost` then `claim`, so an expired in-flight loop is taken over through the
  chart and the transition history shows both events.
- **Mine runs inline.** The miner is a pure computation bounded by three knobs; a separate job adds a state
  machine and a store for no gain.
- **Extra refusals.** `LOOP_NOT_CLAIMABLE` (finished or paused loop) and `GAP_NOT_OFFERED` (settle without an
  offer) close the cases the seven listed codes leave open.
- **Queue order has no served consumer yet.** `LoopQueue` fixes the total scheduling order; a claim-next op
  that enumerates loops needs its own row.

## Semantic enrichment (R614.2)

- The behaviours are pure functions in the enrichment crate with the three knobs as range-checked
  parameters; the served `SemanticEnrich` method (R614.3) is their only caller.
- A card node id derives from the subject and the prompt digest, so replacement is a plain write to the same id.
- Classification refuses a vector whose dimension differs from a centroid (`VECTOR_DIMENSION_MISMATCH`)
  rather than comparing a prefix.

## Family answers and utterance binding (R001.101.3, R001.101.5)

Decision: a family's typed answer is one closed `FamilyAnswer` enum carried as
the record's single `answer` field, so new families add a variant and never a
record field; the task plan moved into it (wire field `task_plan` -> `answer`).
Per-kind behaviour that a stage needs is a `DecisionFamily` hook
(`binds_utterance`), never a `QuestionKind` comparison in a stage file.

## Primitive contract source and graph belief slices (R036.100.1, R088.1)

- A primitive contract is read from component attributes, not a new entry field: the entry already carries a closed attribute map, versioning and a definition digest, so the contract is bound by the same digest and a component that declares none stays legal (`primitive: None` skips the checks).
- A graph belief slice appends `BELIEF AS OF t` to the candidate plan instead of leading with it: over empty input the operator yields every live row, which could add options; appended, it only narrows the candidate rows. A slice with any candidate absent at `t` is an unknown fact, never a smaller option set.

## Topology admission (R046.750, R046.751)

The plan carries no depth, so `admit_topology` takes the template's depth beside the plan. The cap knobs
(`topology.max_width`, `topology.max_depth`, `topology.max_rounds`) live in the decision knob registry
(`knob_families/topology.rs`) and only tighten the topology policy's and the request's caps; the solver and the
admission therefore hold the plan to one set of caps. A breach after solving abstains the record with the refusal
code, never a plan. The hot-path budget rides the existing `cargo xtask decide-budgets` check through
`group_budgets`, not a second script; the admit group is `decide/topology_admit` so the served family group of
R111.1 keeps the name `decide/topology`.

## Standalone topology question (R111.1)

`Decide` of kind `Topology` is the assembly's topology question asked of one template with no agent variables.
`medulla_compute::assemble::decide_topology` shares the posing rule (`pose_for`), the rows (`Question::extend`), the
solver and the cap admission with `AgentAssemble`, so the two cannot disagree on a plan. Decisions:

- The question is one typed parameter, `topology`, naming one template. Choosing among templates stays with
  `AgentAssemble`; a flat choice would otherwise duplicate its enumeration.
- Schema entailments and capacity headroom are observations of the engine, not caller claims: the server fills
  `TopologyQuestion::read` before deciding and refuses a caller-supplied value. The filled parameter is part of the
  sealed inputs, so a replay reads the same facts.
- The record is a claim, not a proof: the weakest premise is the publisher's topology claim (and the headroom is an
  observation), exactly as for `AgentAssemble` (`assemble/tests/topology.rs`). The solver certificate is what makes the
  resolution kind `Optimization`.
- An unreadable schema or graph is `TOPOLOGY_SCHEMA_UNAVAILABLE`; a template that cannot answer is an abstention
  with `AbstainReason::Infeasible` or `BudgetExhausted`.

## Run credit (R100.102)

`DecisionLog` `Learn` with a `RunOutcome` credits a delegated run. Decisions:

- Cited rows count as positives and uncited returned rows as hard negatives only when the run succeeded. A failed
  run's citations are not evidence of relevance (the same rule as the retrieval verdict: nothing is learned from a
  run that was not a success), but its steps are still credited, because the reward is the caller's own judgement of
  each step.
- A step's `baseline_revision` is the revision of the baseline its advantage was measured against, read before the
  update; a capability with no stored baseline reads revision 0.
- Baseline revisions are stored with an inverted revision (`u32::MAX - revision`) in the key, so the head is one page
  read however many revisions exist. The receipt and every revision commit in one atomic batch; a writer that lost a
  concurrent revision retries once against the new head.
- The receipt carries `outcome_digest` so a replay compares content without a second row, and its evidence premises.
- Feedback events for the document-boost store (federated-query R705.3) are derived from the stored run receipts by
  that store, not appended by `record_run`: the run write stays one atomic batch inside the decision artifact store
  and the decision-engine handler takes no dependency on the retrieval crate.
- Profile-use grants (R036.106) are rows in their own owner table, not fields of the authorization image, so a grant
  never changes the policy or identity digests a reservation records. A grant has a lifecycle (active, revoked), so it
  is the explicit `ProfileGrantMachine`: one persisted `state` field, one event `Revoke`, a second revoke refused with a
  typed `TRANSITION_REFUSED`; the change time is `state_changed_at_ms`, never a nullable `revoked_at_ms`. A new grant is
  refused with `RBAC_RESERVED` while a reservation holds the image, because granting changes who may use a profile.
- The RBAC layout upgrade is one row of the shared offline upgrade registry (`RBAC_BEFORE_PROFILE_GRANTS`) rather than a
  second private migration path, so the operator `store-upgrade` command applies it with the same inspection and
  byte-fingerprint rechecks as every other owner file. An ordinary `RbacStore::open` of a predecessor refuses with
  `RBAC_LAYOUT_OUTDATED` and writes nothing.

## Coordinator decision certificate and the shared commit path (R036.105.1, R036.105.2, R113.2.5, R113.3.1.1)

- **Own table, not a reserved key.** The certificate is stored in `xshard_decision_certificate`, a table of its own with its own storage lineage row and an offline-upgrade registry entry. A reserved key under `XSHARD_PREPARE` would leak into the prepare scan, the backup census and shard migration, which all treat that table's keys as `(txn_id, group_id)` prepares. The new table is added to the backup census and the migration copy explicitly instead.
- **Legacy rows never count.** A terminal `xshard_decision` value without a certificate is legacy evidence. Recovery resolves it as abort and refuses with `CERTIFICATE_LEGACY_ROW`; the upgrade does not invent certificates.
- **The deadline is a registry knob.** `xshard.decision_deadline_ms` (default 30 s, range 1 s to 10 min, tunable by the operator only through the startup knob loader) bounds how long a prepared reservation may wait for its COMMIT. An expired COMMIT records ABORT with the certificate; an ABORT never expires. The storage writer thread sets `decided_ms` so the clock that decides expiry is the one that serialises the write.
- **One coordinator decision for every owner.** The Agent Library, the capacity ledger and RBAC are separate owner files, so none can commit the others. The durable coordinator decision is the single commit point; each owner resolves from it, and recovery finishes any owner that stopped between the decision and its own write.
- **Evidence and record share an owner.** The decision record and the graph evidence are both Agent Library rows, so they commit in one owner transaction; only the capacity lease is a second participant. This keeps the participant count at the minimum and avoids a second capacity authority.
- **Retry allowance is a table, not a counter.** The tombstone row is retained so a restart never restores the allowance; it is an allowance row, not a decision record, which keeps R113.2.3's rule that a denial leaves no decision record.

## Thought search wiring (R750.750 to R750.754)

- **Knobs are decision knobs.** The five `thought_search.*` knobs are `KnobSpec` rows in the decision knob registry, read from the pinned policy with `DecisionPolicy::knob` and recorded as `knob:` premises, like the harness-contrast knobs. They are not server startup knobs: the server loader's own rule is that decision knobs live only in the decision registry, and evolution tunes them through knob-set revisions.
- **Candidates are the leaf ids.** `Decide` needs a candidate source; the family declares the frontier leaves as options so the record's candidate digest covers exactly what was ranked. An empty frontier is refused, because a declared source names at least one option.
- **A budget stop abstains.** The answer still carries `Stop{certified_gap}`; the outcome is `Abstained` with `BudgetExhausted` naming the best node, resolution `Optimization`, evidence `Claim` (scores are caller claims).
- **A missing strategy is unknown.** A task class absent from `DecisionPolicy.reasoning` refuses `THOUGHT_STRATEGY_UNKNOWN`; there is no silent default strategy.
## Drift quality, staleness and region selection (R174.8.2.1)

- **Quality decay is a rolling MRR against an activation baseline.** The monitor keeps the last `drift.quality_window` reciprocal ranks of cited outcomes and compares their mean with the MRR measured at activation. A decay above `drift.quality_decay_pct` percent fires after two consecutive evaluations, like every other signal. With no baseline or no outcome the signal is simply absent.
- **Staleness is the `stale_index` rule, declared once.** The lag of the graph version over the version the index is embedded through is compared with `discover.max_version_lag`. The knob is declared beside the monitor; the discover quality verdict (R089.2) reads the same knob rather than declaring a second one.
- **The changed-node bitmap is run-length compressed over revisions.** Marks keep sorted, disjoint, non-adjacent inclusive runs, so memory grows with the number of contiguous ranges, not with writes. A plan names only firing shards; a shard with changes but no firing signal contributes nothing. Beyond 4096 regions the smallest gaps are joined first, so the plan stays a superset of every change and never drops one.
## Trajectory decisions (R140.100 to R140.103)

- **Pure decisions, caller-supplied facts.** Each decision is a pure function in `decision/task_plan/`: knobs, the clock, the stored outcome records and the caller tenant are arguments. The served route (R140.104) reads the policy knobs, the clock and `LogReader` and passes them in, so the unit proofs need no store.
- **Knobs are policy knobs.** `trajectory.*`, `breadth.*` and `pairwise.*` are declared in `knob_families/trajectory.rs` and registered in the decision registry; a value outside the declared range is held to the nearest bound when read.
- **The initial breadth is clamped like every result.** `breadth.initial` has range [1, 16] and `breadth.max` may be set lower; clamping to `[1, breadth.max]` keeps the invariant that no decision exceeds the maximum.
- **The previous breadth is part of a present history.** The decision digest covers it, so the request carries it beside the cited attempts, and the engine never infers it from a stored outcome.
- **A refusal never degrades to a default.** A missing, foreign or moved outcome refuses; it is never read as a zero outcome. Duplicate pairs in a pairwise ranking are accepted only when they are the same record.

## R143.2: disclosure kernel inputs and refusals
The kernel takes one `DisclosureInput` plus the prior event, and the caller resolves `disclosure.timeout` through the pinned policy (`instruction_disclosure::timeout_s`), so the stats crate never reads a policy itself. Every refusal is a registered `DISCLOSURE_*` code in the types crate (`REFUSALS`, listed in `codes::module_tables`) rather than a free string. The `disclosure.*` knob table is registered in `knob_families::REGISTRY`; it is a decision-plane knob, so it has no `knob-table.md` row (DE-R154.1).

## R141.101: shared benchmark types and rounding
`RevisionRef` and `ChangeKind` live in the types crate `memory_benchmark.rs`; R141.100 (rewrite) and R141.104 (admission) import them from there, so there is one definition. The kernel resolves the answer normalization with the NFC and lower-case rules named by the row, collapses whitespace and trims, and divides with one half-to-even helper for both the per-query ppm values and their mean. The discard verdict carries every failing reason (not only the first), in the order `RECALL_BELOW_MIN`, `ACCURACY_BELOW_MIN`, `REGRESSION_ABOVE_MAX`, so each failed metric is visible on its own.
## Where `SemanticEnrich` runs and what counts as a schedule (R614.3)

- The handler is a graph-scoped route in `medulla-server-graph` (`graph_pipeline/semantic_enrichment.rs`), reached from `route_web_ingest` beside `EnrichDocument`. It is not in `medulla-handler-retrieve`: commit authority (the placement fence and the ChangeEnvelope applier) lives in server-graph, and h-retrieve depends on neither ingest nor enrichment. One path commits.
- A schedule decision counts when it is a committed `DecisionLogEntry` of question kind `EnrichmentSchedule`, visible to the caller (tenant-wide, or committed by the caller), whose executed option (acted or explored) is exactly `semantic:<op>:<subject>`. An advisory or abstained decision executes nothing and schedules nothing. The check runs first, so an unscheduled call reads no graph data.
- Classify reads the Document vector from the semantic store, or embeds the Document text off the request lock; topic centroids are the stored vectors of `Topic` nodes of the requested taxonomy. Project reads the visible nodes of the label in id order, at most `enrichment.projection_batch`, and reports `more`.
- **Context-budget relevance and token cost (R029.2.2).** A source's relevance is the pinned head's score (the softmax probability of a listwise head, else the logit) read through a `refine` family hook after the ladder; `context.tokens` is a whole token count carried on Q32. The partition replaces the ladder outcome with advisory scores of the selected sources and seals one `context_source:<id>=<selected or reason>` claim premise per source. A named source that is not visible is `unauthorized` under the caller's own string; with no head reading the ladder abstention stands.

## Family premises computed at conclude time (R136.5, R136.6, R137.4, R137.5)
A family whose premises need what only its conclude stage reads (a model-profile lookup, the tallies of a round, the cost of an allocation) returns them on `Executed.family_premises` as `FamilyPremise` values; its `premises` hook seals them. A premise sourced from the policy is bound to the digest of the policy in force at seal time, so a family never needs the digest while it concludes. One mechanism serves every such family; no family reads storage a second time to rebuild its premises.

Over-window refusals use the registered code `CONTEXT_BUDGET_TOO_MANY_ITEMS` (the row text previously named an unregistered `CONTEXT_TOO_MANY_ITEMS`). A round with no declared fixes and no regressions abstains through `AbstainReason::Family` with `ROUND_NO_PREDICTION`; allocation refusals keep the `PARAMETER_INVALID` wire error naming the registered `ALLOCATION_*` code and its detail. All three codes are registered in `codes.rs` family tables for their question kinds.

## One `refine` hook, one `premises` signature, and two context questions (DE-REFINE-HOOK)
`DecisionFamily::refine` takes the request (`None` when a logged record is replayed), the pinned head, the visible candidate views, the policy digest and the executed answer, and returns the refined answer. It runs after both a family's own `conclude` and the shared ladder, so the rank family (calibrated ordering) and the source-selection family (token-budget partition) share it. `premises` takes the request, the executed answer and the policy digest; a family seals either what it computed at conclude time (`Executed.family_premises`) or what its refinement left on the executed answer (`Executed.context_selection`) through that one hook. On replay the source-selection family keeps the stored answer, because a replay has neither the request nor the views.

Two features had claimed the `context_budget` kind with different questions: which sources fit a token budget (R029.2.2, candidates plus `context.token_budget`) and how to split a prompt longer than the model window (R137.3 to R137.6, `prompt_tokens` and one `plan` option). A hook that validates declared options has no request to read, so one kind cannot tell the two apart without guessing from option names. The kinds are therefore separate: `QuestionKind::ContextBudget` keeps source selection and `QuestionKind::OverWindowPlan` (`over_window_plan`) carries the over-window plan, with its own family file and test file. The R137.3 to R137.6 rows name those paths.

## Instruction disclosure reads versions from the named graph (R137.100)
Versions are tenant graph nodes `instruction-version:<set>:<version>` carrying the engine-owned marker `_instruction_version` and their own `tenant_id`; the family enumerates a set's nodes by that id prefix in the caller's row-level-filtered view (the `graph` param), strictly decodes them, and drops any node that is not a well-formed version of the caller's tenant. A set with no visible version refuses `DISCLOSURE_UNAUTHORIZED` whether it is missing or another tenant's, so the answer leaks no existence. The latest version is the highest `version` among the versions the phase allows; a pinned digest is checked against the version selected for its set, and a pin on a set that selected nothing is ignored because nothing is being disclosed. `occurred_triggers` on an `initial` question is a parameter error. `run_id` and `sequence` are recorded as a Claim premise; they do not change the selection. The one empty case (a runtime question whose triggers released nothing) answers an empty advisory, which is the withheld state. Premises sealed from the answer use the `Observation` provenance naming the version node.

## Alignment mapping data is validated by one aligned-entity shape (R099.1)

- The world-model shapes document gains `:AlignedEntityShape`, targeted by `sh:targetSubjectsOf` both `:wikidataId` and `skos:exactMatch`, so an entity that carries an exact match but no key is also checked. It requires exactly one `wikidataId` (a Q-number) and IRI-only `skos:exactMatch` targets. No new class is declared: the shape targets whatever entity is aligned, and the fixture entities keep their world-model classes (taxon, region, nutrient, environment term).
- The fixture is validated through the composed shapes the pack import uses (`validate_and_compose`), not a private copy. The exact-key lookup is a lookup over the parsed fixture on the `wikidataId` literal; each key resolves exactly one entity.
- The pinned digest of the `world-model-shapes` catalog entry follows the document.

## Primitive checks on `AgentAssemble` (R036.100.3)

- `AgentAssemble` answers a sealed `DecisionRecord`, so a failed edge or replacement check is an abstention in that record (resolution kind Abstention, one `AbstainReason::Surface` under the assemble origin per failure), not a transport error. The checks are pure and run inside `decide`, beside the elimination screen, so `DecisionCommit` re-derives the same record from the stored inputs.
- The edge cap is the exception: `primitive.max_edges` is a registry knob that the compute crate cannot read and that must not enter the record's inputs unpinned. The server admits the request size before anything is read and refuses with `PRIMITIVE_GRAPH_TOO_LARGE`. The request wire bound (1024) is the knob's upper range.
- The six `PRIMITIVE_*` codes are registered in `codes::FOLDED` (R036.100.2 declared the strings only); `PrimitiveRefusal` implements `DecisionRefusal`.
- `primitive_edges` and `replacements` are skipped on the wire when empty, so existing requests, digests and record versions are unchanged.
- The removed option of a failed edge is its consumer; of a failed replacement, the new primitive. `Violation::PrimitiveContract { code }` is an additive variant.

## Replay event ordering (R088.2.1)

- Sequence numbers start at the first event's own number and then increase by one; the stream is checked in the order given. A repeat of an applied number is idempotent only when its content digest (SHA-256 of the canonical encoding) is equal; otherwise it is `REPLAY_DUPLICATE_CONFLICT`. A number behind the last applied one that was never applied is `REPLAY_OUT_OF_ORDER`; one that skips ahead is `REPLAY_SEQUENCE_GAP`. The three codes are variants of `StatisticalErrorCode`, so they are registered with the rest of the replay codes.
- `ReplayReceipt.policy` is the existing `DecisionPolicyRef`; no second policy reference type is introduced.
- The cursor is `<seq>:<digest>` of the last applied event, computed by `cursor_of` and returned by `order_events`; resuming from a cursor and the served receipt belong to the root slice test of R088.2.
## Scoped adapter scope membership and monitor trigger (R174.7.3)
Decision: a judged retrieval belongs to a corpus scope when its recorded plan template anchors on that corpus class, and to a capability scope when its template's task class is that capability; the graph scope covers all. A scope that no judged retrieval of the tenant belongs to is refused `ADAPTER_SCOPE_UNKNOWN`. The monitor is one governed learning write (`MonitorAdapter`) that reads the scope's active adapter and the outcomes judged in a window, and moves the pointer back itself when the Wilson upper bound of the win rate falls below one half, so rollback has one writer and one receipt. A refit's `parent_digest` is the scope's active adapter and its `revision` the parent's plus one.

## Index-side adapters (R174.7.3.2)
Decision: the transform `W = I + sum(g_i u_i u_i^T)` is symmetric, so `q . (W d) = (W q) . d`: an index-side adapter is the same fit as the query-side one, evaluated by the same held-out comparison, and its receipt records `side = index`. The side is a field of the adapter body (left out of the canonical bytes when it is `query`, so existing digests hold), because the stored adapter is keyed by body digest and two sides of equal directions would otherwise overwrite one receipt. An index adapter is materialized, never pointer-activated: the generation cycle applies it to the active generation's stored vectors, the existing generation receipt qualifies the shadow, and the generation pointer move is the activation. The cycle then queries the shadow with the base query. A node the active generation does not embed (or the caller cannot see) is left unembedded, which the receipt's embedded-count rule rejects if it leaves the shadow smaller than the active generation. Background capacity for such a cycle is CPU, not an embedding endpoint.

## Robust transfer across backbones (R059.1.1 to R059.1.3)

- **The skill identity rides on the binding.** `BackboneBinding` carries `skill_key` beside the backbone, task distribution, dataset and metric, so one evaluation names everything it was run under and the read groups by backbone within the requested skill. A malformed binding (empty id or revision, a digest that is not 64 lowercase hex characters) is refused when the evaluation is joined, never stored.
- **No layout change.** The `backbone` field is omitted from a stored evaluation when absent, so every existing stored evaluation keeps its bytes and its digest; the evaluation artifact is a self-describing row, not a table layout, so no offline upgrade step applies.
- **Reuse of the one label rule.** `robust_transfer` reads `label_use` from the aggregate (independent, uncensored, at or above the fidelity floor, not a claim); there is no second rule. Group rates use the same Beta-Binomial pooling as the aggregate, under one root of backbone leaves.
- **Refusals are registered codes.** `BACKBONE_MISSING`, `BACKBONE_DUPLICATE`, `TRANSFER_TOO_FEW_BACKBONES` and `TRANSFER_SAMPLES_BELOW_MIN` live in `transfer::REFUSALS` and join the code-uniqueness test; the served read renders them as `CODE: detail`.
- **Knobs are registry knobs.** `transfer.min_backbones` and `transfer.min_samples` are declared in `knob_config.rs` with `knob-table.md` rows; the handler reads the resolved values and passes them to the kernel as parameters.
- **Premises belong to the estimate.** The aggregate read has no decision record, so `TransferEstimate` carries `evidence_class` (the weakest label class) and its own `premises`: `transfer.robust_rate` and `transfer.min_backbone` at that class, plus one Definition premise per knob bound to a digest of the resolved knob values.
- **Skill candidates share the transfer read (R059.2).** `skill_candidates` is computed on every `DecisionLog` aggregate from the same joined rows and the one `label_use` rule: an option under one question qualifies at `transfer.skill_after_successes` independent successful labels from at least `transfer.min_rollouts` distinct records. Counting evaluations and records separately is what makes one record judged by several evaluators count once towards the rollout floor. The knobs sit beside the other `transfer.*` registry knobs, because the aggregate read takes no pinned policy; when DE-R059.1-KNOBS moves the `transfer.*` knobs into policy knob families, all four move together. Each row carries its own `premise` (the aggregate has no decision record).
- **Not built in this item.** R121.100 would register `QuestionKind::StepVerification` and a family at the paths the parked step-verification family already uses (spec/fcontinue-w1-decision-engine-5, R753.755), and R118.1.2.4 waits on the wire work of R118.1.2.2/.3.

## R044.2.2: where the served A2A routing family reads graphs and keeps its refusals

The family reads the request's `AgentLibrary` scope through `library_candidates`, so the tenant binding and visibility filter are the ones every library question uses; a graph published by another tenant is never a known id. The refusal table is declared in `medulla-decision-types` (`a2a_route.rs`) because `codes::FAMILY_TABLES` lives there and `medulla-decision-outcome-types` depends on it; the routing function `A2ARoutingResolution::route` stays in the outcome-types crate and the family calls it. The matched graph is sealed as a `Publisher` premise with the graph's content digest; an abstention carries `Claim` evidence and the default abstention resolution.
## Served event replay (R088.2.2)

- An event names the gold items its decision later joined through `outcome_refs` (item ids); the replayed steps are exactly those admitted items, so the walk-forward kernel, look-ahead check and statistics stay the one path. An outcome reference that names no admitted item refuses with `REPLAY_SPEC_INVALID`.
- "The AS OF snapshot of the event time" for a pinned component is the latest revision at or before `event_time_ms` in the component revision history; a different definition digest, or no revision yet, refuses with the new `REPLAY_SNAPSHOT_CHANGED`. The existing `COMPONENT_PIN_MISMATCH` is about live pins and is not reused.
- Resuming: the spec carries the whole stream plus `resume_cursor`. The cursor must name an event of the stream and a stored earlier run (row `replay-cursor:<cursor>` holding that run's digest, written once by the first run to reach it) whose receipt holds the same event digests up to it. Events up to the cursor are not re-checked against their snapshots; the tail is. The result digest excludes the cursor, so a resumed replay equals the whole replay.
- `ReplaySpec.events`, `ReplaySpec.resume_cursor` and `EvaluationRun.event_receipt` are skipped on the wire when empty, so existing specs, run digests and stored runs are unchanged; no layout change.
- A policy-dependent replay that names an off-policy estimator is run as the off-policy evaluation, as R119 says; without one it refuses.

## Entity documents become alignment claims (R099.2)

- **One mapping, resolved from the pack.** The request names a connector and an exact mapping reference (`EnrichDocumentRequest.alignment`); the server resolves it through the pack resolver the source-ingest path uses, so a caller never supplies mapping text. A JSON entity document with no named mapping refuses `ALIGNMENT_NO_MAPPING`.
- **The IRI pattern is a typed mapping field.** `ConnectorSchemaMapping.entity_iri_prefix` is an optional field omitted when absent, so a stored mapping keeps its bytes and digest (the same shape as `datatypes`, proven by `connector_schema_datatypes`); no layout change and no upgrade step apply. Mapping keys cannot hold an IRI (`/` and `#` are forbidden), which rules out keying by pattern.
- **Facts are claim nodes, not properties on the entity.** A fact that carries evidence class and a content digest needs its own record, so each alignment is an `AlignmentClaim` node plus a `hasAlignmentClaim` edge, and `skos:exactMatch` edges carry the same class and digest. The local entity's own properties are never rewritten and nothing is removed; R032 decides every merge. External IRIs are `ExternalEntity` nodes keyed by IRI, so one external entity is shared by every local entity that claims it.
- **Which local entity a document is about.** The mapping's other fields name properties of the mapping's ontology class (for example `termCurie`); the local entities whose properties equal the document's values are the candidates. Zero candidates write nothing and the receipt lists no claim.
- **Ambiguity covers existing claims.** The key is held by an entity through its own `wikidataId` or through an `AlignmentClaim`; more than one distinct holder, counting the candidates, refuses `ALIGNMENT_AMBIGUOUS` and lists them.
- **Receipt.** The existing `EnrichDocumentReceipt` is reused (no chunks, embedder `none`, chunker `alignment`) with `alignment_claims` listing the claim node ids. The write-set is keyed by the digest of its methods, so an unchanged document and local state replays without a new commit.
## Ordering usage guidance steps (R177.2)
Decision: `:precedes` is a hard constraint and a success rate only chooses among steps that are ready at the same time. Ready steps are scanned in tool-id order, so the pairwise rule (rate when both tools have `usage.min_trials` outcomes, otherwise tool id) is applied the same way for any input order. Why: a pairwise rule that mixes a rate with an id fallback is not transitive, so a fixed scan order is what keeps the answer reproducible.

## Research walk: what counts against the node budget and the value floor (R705.2)
Decision: the node budget counts sources read, so the result count never bounds the walk. The floor is tested on the best queued expected value before a read, so a source at or below the floor is never read and ends the walk. Links are queued once per source (a source reached by two paths keeps the shallower first reach), and a source whose depth would exceed `research.depth_limit` is skipped, not queued. Why: the walk is bounded by work done, not by what it returns, and the heap makes the best remaining value the only value the stop rule needs.

## Matching: what the entropy guard removes (R707.2)
Decision: a name at or above `match.entropy_mbit` contributes no token similarity, so two features that share only such a name score at most the label and embedding weights and fall below `match.score_min` unless the embeddings agree. Entropy is computed with an integer base-2 logarithm (Q20), so the guard is the same on every platform and needs no float transcendental. Blocks are filled in feature id order so the cap is reproducible; the count of features past the cap is returned, not hidden.
## PromQL series functions and the golden equivalence test (R117.1.1)

- PromQL series functions are named `medulla_<func>`, the same spelling the SQL window functions use, one per `SIGNATURES` entry; a PromQL name that merely matches a bare kernel name (`abs`, `lag`) never shadows a built-in PromQL function.
- A call takes its range vectors first (one or two, per the signature) and then numeric parameters; the planner compiles it to the shared `Program` and holds no evaluator of its own. Each series' points inside the range window are fed in timestamp order and the sample is the value at the last point (none while warming up). Two-series calls pair series whose labels agree ignoring the metric name, on the timestamps both carry. A window that holds the whole history therefore equals the UQL and SQL whole-history result.
- The reference vectors are not copied: the test reads the existing pandas reference fixture and a small manifest names the functions, parameters and reference case; `div` is checked against the `x / y` oracle (CONTRACT-R004, FIN-R013.2.6: no committed generated artifacts).
- `medulla-tsdb`'s `promql` feature now implies `derive`, because the series functions run the derive program.

## R118.1.2.3: how the Query readers read the governed reliability

- One resolver: `medulla_exec::exec::reliability::resolve` (graph propagated belief as prior, the caller's visible decision log as the estimate). The `SOURCE RELIABILITY` stage, `EpistemicStatus` and `RankByProvenance` all call it; none reads a number the caller supplies.
- `RetrievalCandidateWire` is request-only, so it carries the candidate's `source_id` and the engine resolves it. The typed `SourceReliability` rides the result (`RankedResultWire.source_reliability`, `AuthorityPolicyWire.source_reliability`). A request with the old scalar is refused at decode.
- An abstaining source (`InsufficientHistory`) feeds `None` into the epistemic crate's `RetrievalCandidate.source_reliability`; the reliability component then counts 0.0, the same honest "unknown" an absent calibration gets. No prior is substituted.
- `EpistemicStatus` applies only an `Estimated` mean as the policy's reliability multiplier; `Absent` keeps the default multiplier (the node's own propagated belief is already the prior) and `InsufficientHistory` applies nothing.
- `RankByProvenance` now reads a graph snapshot for priors, so it moved from the pure-compute exceptions to `RLS_ROUTED` and the handler `rls.filter_view`s the snapshot first.
- The decision log is bound from the verified carrier only (`served_reputation_source`, shared with the plan leg); without a carrier or decide handler the reader answers `Absent`.
- Generated Python models are not regenerated by hand (CONTRACT-R004: no committed generated artifacts).
## Capability designation index: design calls (R172.2 to R172.6)

- Question weights and knobs. A question carries its own `weights` (cosine, reward, prior). The knobs `designation.reward_weight` and `designation.prior_weight` are the ceilings a question's reward and prior weight is clamped to, so a caller can never weigh learned reward or the ontology prior above the registry bound. Both knobs default to 0.15.
- One writer per shard publishes a copy of the shard as the next epoch and swaps it atomically (`ArcSwap`); readers hold an `Arc` of one epoch and never wait for a writer. A change batch is applied all or nothing: a refusal discards the working copy, so no partial write is ever visible. The copy is the cost of one batch, not a rebuild: postings, arena and graph are not recomputed.
- A replaced record takes a new slot and tombstones the old one; tombstoned slots leave the postings at once and leave the arena and graph at compaction, which builds a new generation beside the live one.
- A drained shard (no live record) releases its embedding pin, and a record of another dimension then starts a fresh arena as a new generation.
- Reads cover the asking tenant's shard and the commons shard. A visible shard pinned to another embedding version or dimension refuses the whole read, naming the expected and offered value.
- Vectors are stored L2-normalized; the similarity is the inner product. Pools above `designation.flat_threshold` use the existing `HnswIndex::search_filtered` with the pool as the admit predicate; there is no second ANN.

## Task decomposition and skill planning: design calls (R134.3, R134.4)

- One canonicalizer. `decompose_task` (decision-types, `task_plan/decompose.rs`) and `plan_over_skills` (decision-stats, `skill_plan.rs`) both return a `TaskPlanProposal`; `stat_task_plan` hands it to `plan_explicit_tasks`. Neither adds a cycle check or a second plan type: a decomposition or skill query with a cycle gets the shipped `plan_cycle` refusal.
- Wire parameters. `decomposition` is `TypedValue::TaskDecomposition(DecomposeFacts)` and `skill_query` is `TypedValue::SkillPlanQuery(SkillPlanQuery)`; a `task_plan` question still takes exactly one parameter, and the name must match its type. The plan is resolved after the decision policy so the knobs come from the pinned policy; a request with no plan parameter reads no policy there.
- The output task is one of the subtasks (it lists what it combines in `depends_on`), so the proposal needs no synthetic sink. Independence is the empty transitive closure of `depends_on`; the output is excluded from the vote-or-concat decision, because it is the combiner, not a voter.
- Knobs are decision-policy knobs (DE-R059.1-KNOBS) in `knob_families/task_plan.rs`: `task_plan.specialist_min_score`, `skill_plan.bm25_saturation`, `skill_plan.relevance_floor`, `skill_plan.split_prompt_bytes`. Floors are compared as exact integers on Q32 (`score * 1e6 >= floor_micros << 32`); the only float is the BM25 score, quantised once by `quant::q32`.
- Skill text is the component summary plus its declared capabilities, joined by spaces, over `Published` skills the tenant can see (library search is tenant-scoped; another tenant's skill never changes a visible skill's score because BM25 statistics are candidate-local).
- Merge and split. Subtasks merge only within a group of equal chosen skill and equal `depends_on`, packed greedily in id order while the joined prompt stays within `split_prompt_bytes`; the merged task keeps the lowest id and every dependent (and the output id) is remapped. A prompt over the cap splits at line boundaries into `<id>.1`..`<id>.n`, a chain; dependents and the output id move to the last part. A single line longer than the cap is cut at the last character boundary that fits, so a part never exceeds the cap.
- Refusal codes `NO_SPECIALIST_FOR_SUBTASK`, `NO_SKILL_FOR_SUBTASK` and `EMPTY_SKILL_INDEX` are constants beside the existing task-plan codes and name the first uncovered subtask id in id order; the abstention table of R134.6 registers them.
## SQL column admission and the embedding set (R079.4, R079.6)
Decision: the connector sends one `SqlColumnProfile` per column on the `SourceRecord` itself (`column_profiles`, omitted from the canonical bytes when empty so no existing batch digest changes). Medulla alone decides admission in `admit_sql_column`; the column kind is a closed `SqlColumnType` (text, boolean, timestamp, numeric), an enumeration is text whose Q32 distinct ratio is below `embedding.column_min_distinct_ratio`, and free text needs `embedding.column_min_samples` values (default 100). Both are decision-policy knobs beside the other `embedding.*` knobs, read through `AdmissionKnobs::from_policy` as `EnrichDocument` does today (no per-tenant ingest policy exists yet; the engine default is the resolved policy). The embedding set is built in `prepare` from the records the batch actually admitted (a record governance refused contributes nothing) and rides the receipt as observation evidence (`column_exclusions`, `embedding_set`): stored in the receipt node, replayed from it, and outside the receipt digest like `drift`, so no stored layout or digest changes. The served proof lives in the h-admin served harness because only it can import the connector pack a `SourceIngest` needs. R079.6's own L1 test (`prepare_builds_the_embedding_set_from_admitted_columns`) is not written: the served R079.4 test covers `prepare`, and R079.6 stays open until its named test exists.

## Where the R079.6 proof runs
Decision: `prepare` needs an imported connector pack and a durable graph backend, which only the h-admin served harness can stand up, so its direct test lives in `medulla-handler-admin` (`connector_pack/tests/embedding_set.rs`, dev-dependency on `medulla-handler-ingest`) and calls `prepare` with a `PrepareContext` instead of a served `SourceIngest`. `PreparedSourceIngestion::embedding_set()` is the read accessor; no receipt is involved (DECISIONS FQ-R707.6: move the test to a crate that can host it).

## Retrieval feedback demotion (R079.5)
Decisions: the per-class usage is computed from stored facts only. Embedded units of a class are the chunks the stored `DocumentEnrichment` records currently list (class from the record's per-ordinal admissions); citations are the distinct cited span ids of retrieval outcomes recorded inside `embedding.demote_window`, joined to those chunks. The scan lives in `AgentLibraryStore::cited_span_ids_since` because server-graph cannot depend on the decide crate; the `retrieval:` key prefix moved there as one constant. A demoted class skips fresh spans as `Demoted`, but an exact repeat of an already-embedded span still reuses its vector (`SkippedExact`), since reuse makes no embedding call. The receipt's `demoted_classes` names the classes in effect for the call. Both knobs are decision-policy knobs (DE-R059.1-KNOBS).
## Where the R079.5 served proof gets its executed retrieval record
Decision: the L3 test drives the real served chain end to end. It builds the decision-plane `Harness` (public under the `test-support` feature of `medulla-handler-decide`, already a dev-dependency of the root crate) around the served state's own Agent Library, publishes a feature schema into the test tenant, commits a retrieval-plan record through served `Decide` and `DecisionLog` Commit, rewrites that stored entry's outcome to an executed option (the outcome join reads the stored entry, it does not replay), and then records the citation through served `DecisionLog` Learn `RecordOutcome`. No release seam is added.

## Paper admission (R031.100)
- **Relevance is the calibrated probability of a pinned head over two features.** BM25 of `paper.summary` against the platform goals (corpus is the candidate set) and the cosine similarity to the nearest row of the named content graph. A head without a calibration table abstains every candidate with `UNCALIBRATED_CANDIDATE`; no caller or model score is relevance.
- **Nearest-neighbour similarity is a recorded question parameter.** The server reads `GraphVectors::probe` for each staged paper (excluding the paper itself) through the caller's graph ACL and records the result as `nearest_neighbour:<graph_param>` in the request, with the graph version it read at, so a replay of the record recomputes the identical matrix and never reads the live graph.
- **The relevance floor is a decision-policy knob** (`enrichment.relevance_min`, DE-R059.1-KNOBS), read from the policy the `refine` hook receives.
- **The proof trains a head on four archetypes** (both, goals only, graph only, neither) so a paper that matches one signal falls below the floor; a floor of 1.0 shows the threshold itself decides, and the stale and duplicate refusals are asserted by code.
## R036.105.2: the commit handler's order and decisions (decided)
- **Begin first.** `Coordinator::begin` writes the pending marker with the certificate request before either owner reserves, so a changed request for a decided txn id answers `CERTIFICATE_INTENT_CHANGED` before `ADMISSION_ABORTED` or `ADMISSION_INTENT_CHANGED`. An earlier ABORT refuses `CERTIFICATE_DECIDED_ABORT` and an earlier COMMIT resumes with the owners' existing reservations.
- **The vote precedes the decision.** The stale-catalog check is the vote; a NO decides ABORT. The record is written only after a durable COMMIT, and both owners resolve from `recover`, never from the local write result. If the write fails after a durable COMMIT, a retry with the same key resumes and finishes the write.
- **No backend, no commit.** A server without the redb coordinator store refuses `DECISION_COORDINATOR_UNAVAILABLE`; there is no local fallback.
- **Codes are registered.** The four certificate codes and `DECISION_COORDINATOR_UNAVAILABLE` are `DecisionErrorCode` variants.
- **Test clock.** The request time can be overridden only by a `cfg(test)` task-local, so the L3 expiry case needs no sleeping and no release build carries the seam.

## R036.105.1: certificate table placement and integrity (decided)
- The certificate table is the last entry of the graph-shard census slot (not placed beside `xshard_decision`), because the shared table-name macro has one slot for every table added since its frozen body; a predecessor is then the current slot minus the new table, and the pinned layout digest changes with it.
- The stored certificate carries its own SHA-256 trailer in addition to the at-rest cipher, so a flipped byte is refused when no key is configured as well. The intent check (`CERTIFICATE_INTENT_CHANGED`) lives in `store_certificate`, which can decode the sealed value; the storage function only writes bytes.
- The predecessor digest test uses the predecessor file builder rather than a recorded fixture, as the effect-receipts predecessor does: a recorded fixture is evidence taken from a real build run, which a writer cannot make.

## Isotonic calibration of two-class heads (R032.2.1)

- **The positive class is the first option.** A two-option item scores its first option as the positive class. The isotonic map takes that option's temperature-scaled probability on the Q32 grid and returns its calibrated probability; the served distribution is `[g(p0), 1 - g(p0)]`. The map is fitted on the target share of the first option, so a labelled pair that accepts both options counts one half.
- **The served probability equals `IsotonicFit::predict`.** Scores are fitted and served on the Q32 grid, so the stored blocks and the fit agree exactly. A score between blocks reads the lower block; a score below every block reads the first one; a score above reads the last.
- **The conformal and act thresholds run over the isotonic probabilities.** `held_out` maps each distribution through the table before the nonconformity scores, so the coverage claim describes what the head serves.
- **A head with an isotonic table serves two options only.** Any other candidate count refuses with `ISOTONIC_REQUIRES_BINARY`, at fit and at `Decide`.
- **The new field is additive.** `HeadCalibration.isotonic` and `DecisionFitRequest.calibration_method` are omitted when absent, so the bytes and digest of every existing head and request are unchanged; no stored layout changes and no upgrade step is needed. A fit that names `Vector`, `Dirichlet` or `None` refuses with `CALIBRATION_METHOD_UNSUPPORTED`.

## Route pipeline and fast path (R035.750.1)

- **`route.fast_path_max_tokens` is a decision-policy knob.** It is a kernel threshold, so it lives in `knob_families/route.rs`, is pinned through the decision policy and sealed with its digest. The kernel (`decision/route.rs`) takes the bound as an argument and reads no configuration.
- **The learned policy is the shared ladder behind the rule stages.** `route_pipeline` runs the rule stages in fixed order and refuses with the registered `ROUTE_NO_STAGE` when none answers. The family treats that as the ladder's turn, so a route question with no head still abstains with the ladder's own typed reasons; `ROUTE_NO_STAGE` is the pipeline's own refusal, tested on the kernel.
- **Rule stages read declared options.** The fast path classifies options by the `eg:route/fast-path` class the caller declared. A route question over library or graph candidates states no classification at the conclude hook, so it has no rule stage and the ladder decides.
- **A rule-stage answer is a constraint.** It is sealed as an uncalibrated advisory choice at full score, resolved as `Constraint`, with one `route_stage=<stage>` premise of class `Definition` and `Policy` provenance carrying the policy digest. `Executed.route` carries the stage name from the family to the seal.
- **The turn size is the typed int param `route.turn_tokens`.** A negative or non-int value refuses with `PARAMETER_INVALID`; an absent value leaves the question to the ladder.

## Column-to-property score (R033.2.1)

- **The kernel is pure integer Q32.** Jaccard, weights and the sample fraction are `i128` fixed-point values, so the score is reproducible bit for bit. The score is clamped to `[0, 1]`: the three weights are each in `[0, 1]` and may sum above one.
- **Weights are decision-policy knobs.** They are kernel thresholds, so they live in `knob_families/schema_mapping.rs` as `DecimalMicros` knobs and arrive as arguments; the kernel reads no configuration.
- **Names compare as token sets.** A name splits on punctuation and camelCase humps into lowercase tokens; the property side is the IRI's local name. An exact local-name match is equality once case and punctuation are removed.
- **Datatype credit is a closed table.** The same value type is exact (1), a lossless widening (integer to decimal, date to date-time) or a rendering as text is one half, anything else is zero. A property that declares no datatype earns no datatype or sample credit and cannot back a proof or an observation.
- **Evidence classes.** `Proof` needs an exact local-name match and an exact datatype match; `Observation` needs a declared datatype, at least one sample and every sample valid; everything else is `Claim`. A proof outranks an observation. A column whose SQL type is outside the closed table has no `ValueType`; the served family (R033.2.2) refuses it with `SCHEMA_MAPPING_SQL_TYPE_UNKNOWN`.

## Served ResolveEntity pair decision (R032.2.2)

- **`resolve_entity.alpha` is a decision-policy knob.** It is a kernel threshold, so it lives in `knob_families/resolve_entity.rs` (stored as micros, default 0.1, bounds [0.01, 0.5]), is pinned through the decision policy and sealed as a `knob:` premise; it is not a registry knob and has no `knob-table.md` row.
- **`refine` receives the pinned policy.** The act rule needs the policy's knob, which the post-ladder hook did not carry. The one `refine` hook gains `policy: &DecisionPolicy` beside `policy_digest`; every family impl and both callers (`decide_blocking`, the replay verifier) pass it. There is still one hook.
- **The head's alpha is compared in integers.** The head's calibrated alpha is a rational; it is compared to the knob's micros by cross-multiplication, so the bound is exact.
- **An advisory answer abstains.** An uncalibrated advisory outcome (a head that cannot act) abstains with `InsufficientConfidence` rather than naming a pair, because a pair decision that cannot act has no proposal to make.
- **The acting head in the L3 test is built by hand.** An inline-fitted head is always synthetic and never acts, so the test publishes a non-synthetic head with a certified act threshold through the real publish gate, behind a passed receipt written for exactly its bytes.

## Gold-set coverage gate (R032.2.3)

- **The gate runs beside the evaluation, not inside the named-evaluator module.** `stat_evaluator.rs` holds evaluator grants; the coverage the evaluation measures is `FullLabelMetrics.covered` from `evaluate`. `stat_gold_guarantee.rs::apply` holds a finished receipt to the guarantee, so `evaluate` and its many callers keep their signature.
- **The guarantee is asked for by name.** `DecisionEvalRequest.gold_guarantee` and `DecisionEvalReceipt.gold_guarantee` are omitted when absent, so the bytes and digest of every other request and receipt are unchanged and no stored layout changes.
- **The shortfall is a failed gate named by its registered code.** `GOLD_SET_TOO_SMALL` is judged first (a coverage over too few pairs is not believed); `CONFORMAL_COVERAGE_UNMET` otherwise. The receipt fails, and a head cannot be published on a failed receipt.
- **The target alpha is the policy's.** Coverage is held to `1 - resolve_entity.alpha` of the evaluation's policy, the same bound `Decide` acts at, so a head that passes the gate is one the decision may act on at that alpha.

## Team reuse route stage (R035.750.2)

- **Stage order is fast path, team reuse, learned policy.** A short turn is a cheap rule the caller states; evaluated history answers only when no cheaper rule does.
- **History reaches the family through `ExecutionContext.matched`.** `decide_blocking` already reads the caller's own same-context executed decisions (R020.1.1); the context carries them, so the family reads no log itself and tenant and principal isolation stay where they are enforced.
- **An option's judgements are the independent evaluations of the matched decisions that ran it.** A censored evaluation (no success value) counts toward nothing. Among qualifying options the best rate wins, then the most judgements, then the lowest id.
- **Floors are decision-policy knobs.** `route.team_reuse_min_samples` and `route.team_reuse_min_rate` live in `knob_families/route.rs`.
- **Resolution and evidence.** A team-reuse answer resolves as `Statistical`; it seals `route_stage=team_reuse` (class `Definition`, provenance `Policy`, as the fast path) and one `matched_record:<id>` premise (class `Observation`) per matched record of the chosen option. The stage's resolution kind travels on `RouteExecuted`, so `seal` has no per-stage branch.
## Shared commit: one Agent Library transaction for the record and its evidence (R113.2.5)

- The decision-record revision and the evidence graph revision are written in ONE `open_write` transaction: the graph's head compare-and-set and revision row are applied with the same `apply_revision_rows` primitive inside the component write's owner rows, so a failure after the first row leaves neither (proved with a test-only failure seam compiled under `cfg(test)`).
- The evidence graph pins the record through `synthesis_evidence`. The record does not exist yet when the pin would be resolved, so that single pin is checked against the record being written (id, kind, definition digest; a mismatch refuses `DERIVATION_REJECTED`), and every other pin is resolved in the write as an ordinary graph publish does.
- The fence check names the coordinator transaction: a fence held by the commit's own transaction never blocks it; any other holder of a candidate the record was decided over, or of a component the graph pins, refuses `ADMISSION_WRITE_BLOCKED` and nothing is written.
- Open: the evidence revision carries no separate outbox event of its own in this transaction; the decision-record event announces the commit. The handler wiring (coordinator graph participant for the lease slice) is the remaining part of R113.2.5.

## Shared commit handler: one multi-demand acquire inside the certificate coordinator (R113.2.5, R113.2.2)

- **The lease joins the existing coordinator sequence.** `DecisionCommit` already decides through the owner-only certificate coordinator, so no `GraphSlice` or multi-raft is involved. The capacity ledger is the third participant: its checked prepare (`AcquireCapacity`) runs after the owners reserve and before the vote; a denial or refusal decides ABORT and both owners resolve from it. After a durable COMMIT the record and evidence write runs (`commit_topology_decision`); ABORT releases the leases under the same transaction key.
- **One request, all cells.** The ledger already grants a multi-demand acquire all-or-nothing in one write, so one `AcquireCapacity` carries every positive demand instead of one request per cell. It is keyed by the coordinator transaction id, so a resumed commit replays instead of double-acquiring.
- **The evidence graph and the ledger graph come on the wire.** The solved record names no ledger graph and the engine cannot rebuild the evidence graph's shape, so the request carries `topology { capacity_graph, evidence }` (a serde-default optional field; existing callers are unchanged). Evidence sent for a record that leases nothing, or missing for one that does, is refused `DERIVATION_REJECTED`. The caller must hold write access to the capacity graph, and the evidence context is bound to the verified request with the idempotency key suffixed `:evidence`.
- **Premises are served.** The result's `topology.premises` lists `lease:<id>` per lease so the lease set is observable; a replay of a stored record acquires nothing and reports none.
- **Lease lifetime is a registry knob** (`topology.lease_ttl_ms`, default 15 minutes), never a constant.
- **Denial code reuses `CAPACITY_DENIED`** from the engine code vocabulary (same meaning), with the one-time retry allowance of `RetryAllowance` named in the message; R113.2.3 owns its test.
- **R113.2.2 moves to h-decide.** The persistence-records crate cannot reach `DecisionCommit`, so `topology_commit_publishes_capacity_and_evidence` lives beside the cross-owner journey (DECISIONS FQ-R707.6).
- **R113.2.1 test.** The guard test now runs with no persistence configured, because a capacity-capable backend takes the shared path.
- **Denial proof (R113.2.3).** The test takes the whole cell with another holder, so the ledger's own checked acquire answers the denial; the handler decides ABORT (the owner's Agent Library reservation resolves Aborted), writes no record, lease or evidence, and answers `CAPACITY_DENIED` naming the one-time retry allowance. The code is also listed in the `topology_enforcement` refusals table.

## Commit recovery and the repeat refusal (R113.2.4)

- **Repeat of a decided commit is refused, not replayed.** A capacity-backed commit whose record is stored refuses with `COMMIT_ALREADY_DECIDED` (a `DecisionErrorCode`), naming the record, its version and the evidence graph. Before refusing, a durable COMMIT of the same transaction finishes any owner resolution a crash left open (the resolution is idempotent), so the refusal never hides an unresolved reservation. Ordinary records keep the idempotent replay.
- **Interrupted prepare.** A pending marker with no decision whose certificate deadline has passed can no longer be decided COMMIT, so nothing is in flight for it. The next presentation of the same request records presumed abort (`Coordinator::recover`), releases the leases (the acquire replays under the transaction key) and the reservation, and answers `CERTIFICATE_DECIDED_ABORT`. Before the deadline the marker may belong to a live commit and is left alone.
- **Crash seam.** A task-local `CRASH_AT` with the three boundaries (prepare, decision, apply) exists only under `cfg(test)`; it answers `DECISION_COORDINATOR_UNAVAILABLE` and runs no cleanup. The test moved to h-decide (FQ-R707.6): persistence-records cannot reach `DecisionCommit`.
- **Quality decay is a rolling MRR against an activation baseline.** The monitor keeps the last `drift.quality_window` reciprocal ranks of cited outcomes and compares their mean with the MRR measured at activation. A decay above `drift.quality_decay_pct` percent fires after two consecutive evaluations, like every other signal. With no baseline or no outcome the signal is simply absent.
- **Staleness is the `stale_index` rule, declared once.** The lag of the graph version over the version the index is embedded through is compared with `discover.max_version_lag`. The knob is declared beside the monitor; the discover quality verdict (R089.2) reads the same knob rather than declaring a second one.
- **The changed-node bitmap is run-length compressed over revisions.** Marks keep sorted, disjoint, non-adjacent inclusive runs, so memory grows with the number of contiguous ranges, not with writes. A plan names only firing shards; a shard with changes but no firing signal contributes nothing. Beyond 4096 regions the smallest gaps are joined first, so the plan stays a superset of every change and never drops one.

## Refresh dedupe and budgets (R174.9.2)

- **One canonical URL, one digest per URL.** A result is keyed by its canonical URL: scheme and host in lower case, the scheme's default port and the fragment removed, an empty `http` or `https` path written as `/`. A held digest equal to the incoming one is a no-op; another digest supersedes the row. A batch is classified against the held rows as it is read, so a URL repeated inside one batch is stored once, and a malformed result refuses the whole batch before anything is stored.
- **The region mark is a property of the outcome.** `DedupeOutcome::marks_region` is true for a new or superseding row. The pure functions live beside the types in `decision-types`, which cannot see the drift monitor; the wiring row applies the mark through the monitor's changed-revision bitmap.
- **Request allowance is a token bucket over `freshness.window`.** `max_requests` tokens refill evenly across the window, so a burst is bounded and a steady rate is allowed. Cost units are a running total against `max_cost_units`. A refused request spends nothing, and the budget that refused is named (requests or cost).

## Refresh wiring (R174.9.3 to R174.9.5)

- **One read seam, registered by the host.** The refresh reads through a `SearchSourcePort` (binding lookup plus one query read), registered process-wide like the connector row port. Tests register a recorded source; the host registers the federation-backed one (R174.9.3.1). A graph with no binding refuses `SEARCH_SOURCE_UNREGISTERED`, including when no port is registered.
- **A result's content digest is its title, snippet and engine.** The search source returns no page body, so the content a result carries is those three fields, length-framed and hashed with SHA-256. A changed snippet supersedes the row; the page body digest is the fetch path of R174.9.7.
- **Every refusal is decided before the first read.** Policies are checked first, then the budget is charged for every query on a copy of the bucket; the copy replaces the held bucket only when the whole refresh stores. A refused refresh writes no row, no region mark and no receipt.
- **A region is the shard of the URL's host.** Marks are `{shard_id, node_type: Document, revision}` with one revision per new or superseding row, kept as a per-graph counter beside the rows and the receipt in one atomic batch. The drift monitor loads them into its changed-revision bitmap.
- **The request allowance bucket lives in process memory.** It is a rate limiter over `freshness.window`; a restart refills it, which only ever allows a fresh window.


## Ranked skill tree: design calls (R134.9)

- A prior outcome needs a skill attribution the log already carries: an evaluation's `selected_agent` names the skill it judged, and its record's sealed `context_digest` names the context. No second outcome store exists; the tree reads the decision log through the same visibility rules as the exploration match (same tenant, same principal).
- The request's context digest is the sealed `context_digest_of(question, params)` with `outcome_pins` cleared, so a pinned and an unpinned ask of one query share a context and prior plans of the same query match.
- `outcome_revision` is the record's stored evaluation count (the log only appends) and `outcome_digest` is the digest of every stored evaluation (id, success, agent) of the record; a ref is stale when either differs. A caller pins refs through `SkillPlanQuery.outcome_pins`; the engine then uses exactly those records, refusing `STALE_OUTCOME_EVIDENCE` for a missing record, another context or another principal, or a changed outcome. Unpinned asks read the matching log, newest first, at most 64 records.
- The score is exact integer arithmetic on `Q32`: `relevance + weight * (2s - n) / (2n)`, floored, clamped to `[0, 1]`; below `skill_tree.min_outcomes` it is the relevance alone. Equal scores order by skill id.
- A node's parent is the nearest kept ancestor on the `parent` attribute chain. A chain that returns to a skill refuses `SKILL_TREE_CYCLE`; a parent the tenant does not see refuses `SKILL_PARENT_UNKNOWN`.
- The trees are sealed as `TaskPlan.skill_trees`, which is part of the record answer and so of the record digest, and the plan digest is re-bound over them. A plan with no trees keeps its bytes.
- Knob premises (`knob:skill_tree.*`) are added only to a `skill_query` plan, so other task plans keep their premises.
## R038.3: held-item admission reads stored items from a named graph

The held items (compiled run programs, run output proposals) are nodes of the graph the question names, read the way R038.2 reads trust marks: `serve` opens the graph through the caller's access check and row-level filter, so an item the caller may not see is as absent as one never written (`HELD_ITEM_UNKNOWN`) and a foreign tenant is refused `ACCESS_DENIED` before any read. The row keys the family reads are declared in `orchestration-v1.ttl` under `:HeldItem`; the property names carry a `heldItem` prefix because `:verifiedBy` already exists in the SDD vocabulary with another meaning. `lifecycle` is stored data the family only reads (`active` or `retired`); the family never writes it, so it adds no state machine. The refusals (`DIGEST_MISMATCH`, `VERIFIER_NOT_INDEPENDENT`, `PASSES_INSUFFICIENT`, `RETIRED`, `HELD_ITEM_UNKNOWN`, `CRITIQUE_MISSING`) are family abstentions under registered codes; `admitted` and `rejected` are the advisory options (a critique `reject` is the one way to `rejected`). The pass floor `held_item.min_passes` is a decision-policy knob in `knob_families` (DE-R059.1-KNOBS), read from the policy `conclude` receives. The digest is compared as recorded: the stored `content_digest` is the digest of the item, so no re-hash helper is involved (the earlier mention of `digest_text` is dropped from the row). The critique verdict is bound to the item when its `critique_digest` equals the item's content digest; the row's pointer to a CQ-CONN row for the critique verdict class named no existing provider, so the verdict is recorded on the item itself.
- **Context-budget relevance and token cost (R029.2.2).** A source's relevance is the pinned head's score (the softmax probability of a listwise head, else the logit) read through a `refine` family hook after the ladder; `context.tokens` is a whole token count carried on Q32. The partition replaces the ladder outcome with advisory scores of the selected sources and seals one `context_source:<id>=<selected or reason>` claim premise per source. A named source that is not visible is `unauthorized` under the caller's own string; with no head reading the ladder abstention stands.

## R138.101.2: changeset review family (decision)
The family reads its findings from `Declared` options and seals one Claim premise per finding through the one family premises hook (`FamilyPremise`), so the disposition (which depends on the pinned `review.filter_confidence_max`) comes from the resolved policy, never a default. A review with no findings cannot be expressed as a declared source (a declared source names at least one option); a clean review is therefore asked with its examined candidates, and `pass` is the answer when no kept finding reaches `review.block_severity`. The refusals are the registered `REVIEW_*` codes, each also a `StatisticalErrorCode`.

## R139.2: comparative-analysis planner (decision)
The planner is a pure kernel in `medulla-decision-stats`; its knobs (`comparative.*`) are decision-policy knobs registered in `knob_families` (DE-R059.1-KNOBS), resolved into `ComparativeKnobs` by the policy in force, never read from defaults. Thresholds are held in millionths and compared exactly against the Q32 importance (`importance * 10^6 >= min_micros * 2^32`), so a candidate sitting exactly on a minimum qualifies. The synthesis budget is 0, 1 or 2 calls as the row states. A configuration the kernel cannot honour is a typed `PlanRefusal` carrying the registered R139.4 code; the refusal codes live in `medulla-decision-types` beside the plan model so the family table can register them.

## R146.3: temporal basis family (decision)
The family reads the query from `TypedValue::TemporalQuery` and answers advisory with one declared basis, sealed `ResolutionKind::Constraint` and `EvidenceClass::Claim`; the three dates are caller claims. A basis is legal when its date is present; the storage stamp is the one non-optional date, so an unset stamp (0) counts as absent, and a context with no event date, no narrative date and storage 0 has no usable date and the question abstains `TEMPORAL_CONTEXT_MISSING` (as does a request without the parameter). Only the first fallback window of the kernel is named as premises; `temporal.max_retries` of 0 builds none. The `temporal.*` knobs are recorded as knob premises through the shared `knob_premises` arm for the kind. Unmappable options and an inverted window are refusals raised in the constraints stage, before any window is built.

## R161.3/R161.4: correction admission family (decision)
The one declared option is `admit_correction`. The binding rides in `TypedValue::CorrectionBinding` under `correction_binding`; a request without it is a `PARAMETER_INVALID` refusal. `check_receipt_pattern` runs as the hard constraint in the conclude stage, and each of its five codes abstains (`BindingRefusal` implements `DecisionRefusal`, so the abstention carries the registered code and its detail) instead of raising an error, because the row calls every binding refusal an abstention. An admitted correction answers advisory with the claim premises `correction:trace|fix|test=<id>@<digest>` and `correction:receipts=failed_before_passed_after`, sealed `ResolutionKind::Constraint` and `EvidenceClass::Claim`. Nothing is written; the served test snapshots the persist directory around the refusals.

## R162.3/R162.4: field shielding family (decision)
The one declared option is `release_projection`. The request rides in `TypedValue::FieldShielding` under `field_shielding`; a request without it is a `PARAMETER_INVALID` refusal. `release_projection` (in `decision::field_shielding`) runs over the request alone, so a refusal reads and writes nothing. Check order: path depth against the resolved `shielding.max_depth` knob (a decision-policy knob, read through `DecisionPolicy::knob`), required declared inputs against the object paths, then each requested read (shielded before undeclared). Each refusal abstains with its registered code and names the path in the detail. An answered request is advisory, sealed `ResolutionKind::Constraint` with `EvidenceClass::Claim`; the allowed and withheld sets are premises. `FieldPath` already refuses empty segments and more than eight segments at decode, so only a depth under the eight-segment cap can be reached through the knob.

## R148.3: command config family (decision)
The question declares one option, `mode`, so its candidates are not a graph source; the graph rides in a `graph` text param and `stat_decide` opens it through `family::command_view` (the same shape `instruction_disclosure` uses), under the graph ACL and the row-level filter. Nodes are labelled by their `type` property (`CommandMode`, `CommandConfigSchema`) and hold the record body; a node with a `tenant_id` of another tenant is skipped, a node without one belongs to the graph. A mode is chosen by `select_mode` (the requested id, else the `mode.default_mode_id` ordinal read from the resolved policy knob); its schema is the newest revision node of the mode's `schema_id`. The answer is advisory with `mode:<id>` and `config:<digest>`, sealed as an observation constraint; the premise `command_config:decision=<json>` keeps the whole `ModeDecision`, whose `schema_digest` is the SHA-256 of the schema's JSON. The two registered codes cover every refusal: a missing mode, or a mode at another revision than the one the caller expected, is `MODE_UNKNOWN`; a schema violation, a missing schema or a config digest other than the expected one is `CONFIG_INVALID`.

## R159.3: path preference family (decision)
Paths are declared options whose id is the 64-hex `path_id`; other ids are refused at the candidates stage. A path's evidence is the cross-question row of `aggregate_log` over the last `path.window_ms` (so only independent, observed, uncensored labels count, and a path below the aggregate's `min_support` has no row and no evidence), and its skip input is `recent_evaluations`, which reads the same `label_use` rule newest first and ignores synthetic records. Records a caller made from declared candidates are visible only to that caller, so the family needs the verified caller's log reader: `DecisionFamily::conclude_with_log` is the same Solve stage as `conclude` plus the reader, defaulting to `conclude`; a family overrides one of the two. The answer is advisory, sealed `Statistical` with `Observation` evidence; with no eligible path it is an empty advisory, and the per-path eliminated-code abstention and the evidence premises are R159.4 and R159.5. `medulla-handler-decide` gains a dependency on `medulla-decision-rank` for `rank_paths`.

## Delegation quality through DecisionEval (R157.3, R157.4)

- **The arm answers with the stored artifact.** The op is a mutation of the scope's one artifact (`delegation:<scope>`), so it needs no job row: it writes through the decision artifact store with a compare-and-set on the stored bytes. A window that ends before the stored one does not replace it (`replaces_window`); the answer is then the stored artifact with `replaced: false`, so a caller never reads an admission that is not the authoritative one.
- **A window cannot end in the future.** With compare-and-set on `end_ms`, a window ending far ahead of the clock would stop every honest later submission from replacing it; such a window refuses `PARAMETER_INVALID`.
- **Refusals run before any write, in a fixed order.** Malformed input, the future bound, the threshold (`DELEGATION_THRESHOLD_UNDEFINED`), the window span (`DELEGATION_WINDOW_UNSTABLE`), the window age (`DELEGATION_WINDOW_STALE`) and the sample count (`DELEGATION_INSUFFICIENT_SAMPLES`). Only observations inside the window count toward the sample minimum, and a threshold's own `min_observations` replaces the knob.
- **A below-threshold window is not a refusal.** It seals an unadmitted artifact with `DELEGATION_BELOW_THRESHOLD`, the stable reason the gate already carries.
- **The metric set is closed.** A threshold names one of `task_success`, `review_accepted`, `defect_free`; anything else is undefined. The set lives beside the gate so a new measure is one reviewed line.
- **Knobs come from the pinned policy.** `DelegationKnobs` now carries `min_window` and `window_max_age` beside the two the gate used, all read through `DecisionPolicy::knob`, so the served path reads the resolved values and not defaults. The refusal codes join `StatisticalErrorCode` (request refusals) and the registry through `codes::module_tables`.


## Distilled score upload and ranking (R147.3, R147.4, R147.5)

- **Ranking runs before the family hooks.** A `rank` question with a `distilled_scorer` parameter is concluded by `stat_distilled::rank` in the Solve stage: the stored scores are the whole evidence, no head is read, so the `rank` family's calibrated refine (which would abstain every uncalibrated option) is not applied. The family's `premises` hook seals the premises the ranking carries. A replay of such a record is not supported, the same as the other graph-concluded families.
- **Revision pointer.** `distilled/<scorer_id>/latest` holds the newest uploaded revision, moved by compare-and-set when a newer revision is uploaded. A ranking request for another revision than `latest` and an upload of an older one refuse `SCORER_REVISION_STALE`. A scorer with no manifest, or with `score_count` 0, refuses `DISTILLED_SCORER_EMPTY`.
- **The batch stores only new judgments.** A repeated document with an equal score is skipped, so `score_count` is the number of distinct documents and the digest chain advances only on a batch that adds something. A batch of only repeats returns the stored manifest and writes nothing.
- **Write order.** The content-addressed batch row is written first (a replay of equal bytes is allowed), then the manifest by compare-and-set. A crash between the two leaves an unreferenced batch whose judgments a retry skips as equal, so the retry completes the manifest. The rows are not one transaction because the store's atomic write refuses to overwrite the manifest.
- **Fidelity floor.** `distilled.min_fidelity` is compared with `fidelity_lo_q16` of every candidate's score (all candidates, not only the kept `top_k`) without division: `lo * 1_000_000 < floor_micros * 65536`.
- **R147.4 and R147.5 are built with R147.3.** The upload and the ranking share one module, and R147.3's test asserts the premises, so the refusals (R147.4) and the premises (R147.5) are real code with their own named tests.

## Run adjustment family wiring (R158.3)

- **One ledger read, in `conclude`.** The family reads `recent_runs(tenant, child_id, operation, width.window)` from the usage ledger store (R801.2) through `ctx.store`; it needs no decision-log reader, so it uses the plain `conclude` hook. The tenant is the execution context's, so another tenant's records are never read.
- **Declared tiers.** Each declared model option carries a `tier` number on Q32; the whole-number tier is `q32 >> 32`. A model without a `tier` number refuses `PARAMETER_INVALID`.
- **Refusals reach the caller as the kernel names them.** The request refusals of `decide_adjustment` (`ERRORS_UNPARTITIONED`, `ADJUSTMENT_POLICY_UNDEFINED`, `HOST_CEILING_EXCEEDED`, `CURRENT_MODEL_NOT_CANDIDATE`) surface as `PARAMETER_INVALID` with the code first in the detail; `INSUFFICIENT_SAMPLES` is an abstention under the family's registered table. An empty `child_id` or `operation` is passed to the kernel with no ledger read, so the partition refusal is the kernel's.

## Recursion mode and sub-call admission read named tenant graphs (R137.13, R137.15)

- Both kinds open the graph named by their `graph` text param through the same row-level filtered snapshot as `harness_contrast`; the evidence view is built before the executor runs, so the family hook reads a view and never a store. A reference that is absent from that view is indistinguishable from one outside the tenant, which is the point: `SIGNAL_CROSS_TENANT` never confirms that a foreign node exists.
- The signals and the sub-call are JSON-text params. `TypedValue` lives below the outcome types, so a variant for them would invert the crate order; text params decoded by the family are the existing pattern (`json_param`).
- Signal decoding checks presence and sign of every number before decoding, so a negative or missing value is `SIGNAL_INVALID` and never a generic decode error. The digest is checked before freshness, freshness before reference resolution.
- The mode answer lists the option then the reason code. A run above both thresholds reports the output-bytes reason (checked first).
- The family premises hook sees only the request, so the recorded premises of both kinds are derived from the request's own claims; for an admitted sub-call these equal the stored signature. A premise per selected version for R137.100 needs what the sealed answer holds, which is why that row waits for the one refine/premises hook (DECISIONS DE-REFINE-HOOK).
- A model mismatch is `SUBCALL_SIGNATURE_CHANGED`: the signature binds the model, so a different model is a changed signature. The parent of a call is the graph node `run:<parent_run_id>` (the node run ingest writes) plus a non-empty span id.
- The stored signature carries the engine-owned marker `_sub_call_signature`; its fields are declared in the orchestration ontology under their stored names.

## Hot-path span proof, memory knobs and the sealed episode (R153.6, R154.1, R155.1)

- The L3 span journey drives the same ingest helper and `serve_read_span` entry the R153.3 and R153.5 proofs use (table built and stored through `build_and_store_toc`, node properties set from the staged table); the served L4 test goes through the real `SourceIngest` and `ReadSpan` wire with a `source_text` payload, finds the document node by served UQL and reads every section range back byte-identical. Revision comes from the node's stored `source_revision`, not a guess.
- Memory knobs: per DECISIONS DE-R154.1 the table is the existing decision-plane `knob_families/memory.rs`; `entry_max_bytes` and `tenant_max_bytes` are `Fixed` (admission limits are never moved by a knob-set revision). Their enforcement at `MemoryRemember` admission belongs to R651.3/R651.4, which build the handler; this row owns the table and its bounds.
- `Episode` has one constructor (`seal`) that derives the digest and one validation (`validate`) that deserialization calls: an inverted window is `MEMORY_EPISODE_WINDOW_INVALID`, and a body whose digest no longer matches is `MEMORY_EPISODE_DIGEST_MISMATCH`, so a sealed episode cannot be edited in storage unnoticed. A zero-length window is allowed (a single-record episode).

## Episode visibility and validity (R155.2)

- The episode rules are pure functions in `medulla-decision-memory` (`memory/episodes.rs`). They take the `(record id, timestamp_ms)` stamp of each record instead of `MemoryRecord`: `MemoryRecord` (R651.1) is not yet on the integration base, and the rules read only those two fields. R155.3 builds the stamps from the records it loads, so the rules never fork a second record type.
- A refusal is a closed `EpisodeFault` (record set mismatch, out of order, outside the window); the wire refusal codes belong to R155.4.
- Overlap: two windows of one session overlap when they share more than an endpoint, or are the same window. Sharing only an endpoint is allowed, since an episode sealed at `end_ms` and the next one starting at that instant describe adjacent, not shared, time.
- Visibility is `end_ms <= as_of_ms` for the caller's tenant, sorted by `start_ms` then `episode_id`; a sealed episode never appears before its end.

## Run adjustment latency, cost and mid-run rules (R158.7)

- The windows are the usage-ledger records of the same recent runs (per-run latency is the sum of the run's call latencies, per-run cost is priced against the tenant's price entries), not `RunObservationWindow` graph nodes. The family already reads the ledger in one query for the error rate; a second source for the same runs would be a second read. `recent_runs` is now a wrapper over `recent_run_windows`, so there is still one scan.
- The cost unit is the ledger's micro-unit (`predicted_cost_micro`), not an invented minor-unit conversion; a run with an unpriced record has no cost and an unpriced window predicts no cost (ordered last, so the model IRI decides).
- Joint scoring: the tier distance from the target tier, then predicted cost, then model IRI. The width is the target width for every model, held in `[1, host_ceiling]`, so the width never needs a search over the ceiling. A model changes only when the target tier differs from the current one; at the current tier the current model stays even when another model shares the tier.
- `mid_run` is an optional boolean parameter (default false). The refusal is `WIDEN_MID_RUN`, a registered family code.
- Unknown latency abstains `LATENCY_UNKNOWN`; the check follows the minimum-runs check, so an empty window reports `INSUFFICIENT_SAMPLES` first.
- R136.101 criterion review: a regression is a hold (an `Abstained` outcome with `CRITERION_REGRESSION`, premise `criterion.regressed:<id>`), not a request refusal, because the request is well formed and the engine's answer is "do not accept". Different rubrics are not comparable, so that case refuses the request. The report type has no free-text field and rejects unknown fields, so self-reflection cannot enter as a criterion state.
- R138.100.2 generated-code admission: the current attack policy and verifier revisions arrive as request params because the host that runs the verifier owns them; the receipt is bound to the stated `verifier_receipt_digest` so a caller cannot admit against a receipt other than the one it names. A skipped verifier (no receipt) abstains `VERIFIER_RECEIPT_MISSING` rather than refusing, so the admission record states why nothing was admitted. The `verifier.min_cases` knob moved into the decision-types knob registry so a pinned policy can carry it.
## Runtime quota (R133.1 to R133.5)
- The ceiling check is `decide_runtime_quota`'s first pass over every field, so a request above a ceiling refuses before any clamp and, through `family::quota_view`, before the task class graph is opened. The ceilings are `Fixed` knobs, so the engine default policy resolves them for every caller and the early check needs no stored policy.
- A task class override above its ceiling clamps to the ceiling; a request then only tightens that class default.
- Tenant scope: the graph view is already the caller's row-level filtered snapshot. A task class node that carries a `tenant_id` naming another tenant is additionally ignored (answered as a missing class); a node without the field relies on the filter.
- `QuestionKind::RuntimeQuota` needs its family in the same change (the registry match is exhaustive), so R133.1 and R133.2 land with R133.3 to R133.5.
- Not built in this change: R133.8 (terminal commit writes the run trace). `outcome_bundle.rs` already validates a digest-only `RunTrace` receipt shape (R013.1), and the row asks the same receipt to carry the decision-plane `RunTraceRecord`; the two shapes must be reconciled (one trace record) before the commit path is written.
- R136.101 criterion review: a regression is a hold (an `Abstained` outcome with `CRITERION_REGRESSION`, premise `criterion.regressed:<id>`), not a request refusal, because the request is well formed and the engine's answer is "do not accept". Different rubrics are not comparable, so that case refuses the request. The report type has no free-text field and rejects unknown fields, so self-reflection cannot enter as a criterion state.
- R138.100.2 generated-code admission: the current attack policy and verifier revisions arrive as request params because the host that runs the verifier owns them; the receipt is bound to the stated `verifier_receipt_digest` so a caller cannot admit against a receipt other than the one it names. A skipped verifier (no receipt) abstains `VERIFIER_RECEIPT_MISSING` rather than refusing, so the admission record states why nothing was admitted. The `verifier.min_cases` knob moved into the decision-types knob registry so a pinned policy can carry it.

## Criterion review grading and divergence (R136.102, R136.103)
- Grading completeness is a request-shape check, so it runs in the `constraints` hook (the stage-3 hook that sees the request params), not in `validate_candidates`, which only sees declared options. It runs for both reports and refuses the request (`PARAMETER_INVALID` carrying the criterion code) before any comparison, so no verdict exists for an ungraded report. The artifact binding applies to the new report only: the prior report was graded against an earlier artifact by construction.
- Because grading is complete before the review runs, the review's "a criterion the new report no longer grades counts as regressed" rule is reachable only through the pure `review_criteria`; the served path refuses that case as `CRITERION_UNGRADED`. The pure function keeps its rule (unit-tested).
- Check order is rubric digest, ungraded (rubric order by id), artifact, evidence; the first failure is named.
- The divergence history is an optional request param `runs` (oldest first). A request without one carries no judge history, so no divergence evidence exists and none is claimed; a request that carries one is always checked, and the check runs before the criterion comparison (an untrustworthy judge holds the revision whatever its criteria say). The divergence refusal is an abstention (a hold) like a regression, with premises `criterion.divergence=<micros>`, the rubric digest, and the `knob:criterion_review.*` premises. Slopes are exact integer least-squares over the last `window` runs (fewer than two runs: zero divergence), the threshold is exclusive, and both knobs are decision-policy knobs read from the pinned policy (DE-R059.1-KNOBS).

## Served over-window proof (R137.6)
The served Python engine admits one deployment tenant, so the "another tenant" case cannot be a second tenant's request. The L4 test asks for a profile id the tenant does not hold and asserts the engine does not use a window it cannot read (the request window is used and sealed as a claim); the cross-tenant profile read stays proven at L3 by `cross_tenant_profile_is_not_read`. The model-profile publication fixture is a helper in the test file because only this test publishes a profile over the wire.

## Program compilation, insights and tool relevance (R135.2, R135.10, R134.110.1)
- R135.2 needs the literals of each action, and `TraceStep` (R133.1) carried only `action_ref`. Decision: `TraceStep` gains `arguments` (name plus a text, int or bool scalar), omitted when empty so existing serialized traces keep their form. No float scalars: a program parameter is text, int or bool.
- Parameters are numbered by first occurrence across the whole trace; two literals share a name only when kind and value are both equal (text "10" and int 10 stay distinct). A step's action renders the literal as its parameter name, so runs that differ only in literals compile to one program.
- `program.max_steps` is a decision-policy knob in `program_store::KNOBS` (registered in `knob_families::REGISTRY` and resolved for `ProgramLookup` requests); `ProgramKnobs::from_policy` clamps it to the fixed hard cap 40.
- The refusal codes `RUN_NOT_SUCCESSFUL` and `NO_PROGRAM` are registered with `PROGRAM_TOO_LONG` in the `ProgramLookup` refusal table when R135.2 lands, because `compile_program` returns them; R135.4 owns their served proof.
- `lookup_program` takes a slice of stored programs. The artifact store lives in `medulla-handler-decide` (R135.3), which loads the rows and calls it.
- `Insight` and the tool-relevance records live in `medulla-decision-types`; `top_k` is checked both at serde decode (the typed value) and in `from_value`/`validate`, so a request built in memory or decoded off the wire refuses with the same `TOP_K_OUT_OF_RANGE`. The family files for `InsightSelection` and `ToolRelevance` register the kinds only; the served bodies are the rows after R135.10 and R134.110.1.

## Insight selection and tool-rank fusion (R135.11, R134.110.2)
- `insight.min_match` and `insight.max_selected` are decision-policy knobs in `program_store::insight::KNOBS` (registered in `knob_families::REGISTRY`, sealed as premises for `InsightSelection`); `InsightKnobs::from_policy` clamps them to the declared ranges. The match threshold is tested with exact integer arithmetic (`intersection * 1_000_000 >= min_match * union`), never by comparing a rounded value.
- Ordering by match compares the exact fractions, so Q32 rounding never reorders two insights. `match_q32` is the floor of `intersection / union` in Q32.
- Consolidation keeps at most 64 source runs per merged insight (the type bound), the lowest run ids in sorted order; the summed `success_count` and the highest `selection_revision` always survive.
- `tool_relevance.rrf_k` is a decision-policy knob in `tool_relevance::KNOBS` (default 60, [1, 1000], rank units), sealed as a premise for `ToolRelevance`. `EMBEDDING_DIMENSION_MISMATCH` is registered in the `ToolRelevance` refusal table and is a `ToolRelevanceError` variant.
- `fuse_tool_ranks` takes the index entries with their stored embedding and a `visible` flag, and ranks every visible tool inside the role allowlist: a tool no arm ranks stays in the result with score 0, ordered by tool id, so the covering-subset selection (R134.110.3) can still choose it for a required capability. The allowlist is passed by the caller (the `toolset_refs` of the role's published toolset; `None` for an empty `agent_role_iri`).
- The `RunRecord::CompiledProgram` commit carries a `policy: DecisionPolicyRef` because `program.max_steps` is a decision-policy knob and `DecisionLog` has no request policy of its own (DE-R059.1-KNOBS); the handler resolves it with `resolve_policy` and reads `ProgramKnobs::from_policy`. The key is `run_record/compiled_program/<task_signature>`; equal content answers the stored row with `replayed`, other content refuses `IDEMPOTENCY_CONFLICT` (`store_once`).
- The lookup answer carries the stored program as the JSON of its one advisory option `program:<json>` rather than a new `FamilyAnswer` variant: option ids are part of the sealed record and replay, so the answer verifies with no change to the record schema. The family file stays `family/program_store.rs`; `NoProgram` implements `DecisionRefusal` so the abstain reason is a registered family code. A lookup requires a non-empty `task_signature`.
- R135.5 names "the RunTrace node (R133.5)"; the node is written by the terminal commit (R133.8, `ReceiptNode` kind `RunTrace`), R133.5 being the quota premises.
- `tool_relevance.relevance_floor` (default 0.2, DecimalMicros) and `tool_relevance.top_k` (default 50, [1, 50]; the request decides how many below it) are decision-policy knobs in `tool_relevance::KNOBS`, now registered in `knob_families::REGISTRY` with `rrf_k`; `ToolRankingKnobs::from_policy` clamps them. The floor is compared with exact integer arithmetic (`relevance_q32 * 1_000_000 >= floor_micros << 32`). `rank_tools_by_relevance` refuses with `ToolRelevanceRefusal`, whose subset arm reuses the registered `TOOL_SUBSET_*` codes (same meaning, no second code); only `NO_RELEVANT_TOOL` is new, in the `ToolRelevance` refusal table. A tool with no relevance entry has relevance 0.

## Tool relevance serving (R134.110.3, R134.110.4, R134.110.7, R134.751)
- The tool index is derived state kept in `AgentLibraryStore::derived_slot`, not in `ServerState` or a process-wide static: the slot lives and dies with the one library handle, so two libraries (and every test store) never share an entry.
- The library has no generation counter. The generation is the sum of the head `entry_revision` of every `Tool` and `Toolset` component of the tenant, whatever its lifecycle. A publish adds a head or raises one revision and a retirement raises one, so the sum only grows; it is the monotonic `index_revision`. A request compares the heads alone (id, revision, visibility) and reads no component; the cache saves the reads, the text join, the embedding parse and the word index, and keeps unchanged tools by their revision.
- A role is a published `Toolset` component of the tenant; its `requires` of kind `Tool` are the allowlist. A role of another tenant is `UNKNOWN_ROLE`, the same as a role that does not exist.
- A tool without a declared `schema_tokens` has an unknown cost, and an unknown cost is never read as zero, so it is not indexed. Tool embeddings come from the component attribute `embedding_q32` (comma-separated Q32 integers); a malformed value reads as no embedding. Attributes are the entry's documented extension point, so no stored field is added.
- The number of tools has no bound and no knob. A word index beside the tools (`bm25::WordIndex`) gives the same scores as a scoring of every tool, because its statistics come from the tools the question sees; so the filters (role, servers) apply before any score.
- The stage-2 candidate scan and its 64-candidate cap do not apply to `ToolRelevance`: `decide_blocking` takes `indexed_tool_candidates` (the declared scope is checked, no view is read).
- The nightly group `decide/tool_relevance_fleet` serves 25000 tools with a warm cache (p50 40 ms, p99 100 ms, peak 64 MiB in `group_budgets`).

## Insight submission and selection (R135.12, R135.13, R135.14)

- **One run-record answer, a closed stored enum.** `RunRecordStored` carries `stored: StoredRun` (`CompiledProgram` or `Insight`) instead of a program field, so each `RunRecord` variant answers with what it stored and a later variant adds one arm. Hard cutover: the program field is gone and every use is updated.
- **The insight arrives as a wire value.** `RunRecord::Insight` holds the raw JSON value and the handler decodes it with `Insight::from_value`, so an insight whose source list is absent or empty refuses `MISSING_SOURCE_RUN` (the registered code leads the refusal text) instead of failing as an anonymous decode error. Nothing is stored on any refusal.
- **Key and read.** Rows live under `run_record/insight/<sha256 of the context signature>/<insight_id>`. Selection matches by token overlap, not by exact signature, so the family reads the whole `run_record/insight/` prefix of the caller's tenant (bounded, refusing rather than truncating past the scan limit) and calls `select_insights` under the policy's `insight.*` knobs. Another tenant's rows are never in the scan.
- **Abstain.** An empty signature, or one that matches no stored insight, abstains `UNKNOWN_CONTEXT_SIGNATURE` (registered in the family table); a signature stored only for another tenant reads as unknown, like a signature that never existed.
- **Evidence.** One `Observation` premise per selected insight (`insight:id=..;sources=..;match_q32=..;selection_revision=..`); the policy's knob premises already follow from the shared premise builder.

## R135.7 pre-plan receipt (pattern promotion)
- **Where the promotion lives.** The commit request carries `reusable`, `plan_binding` and `preplan_receipt`; the stored program body is unchanged. A verified request writes a `ReusablePattern` (plan binding, receipt, verdict with evidence refs and policy digest) beside the program under `run_record/reusable_pattern/<task_signature>`; `ProgramLookup` indexes it with `program.reusable=true` and receipt-digest claim premises. No second program store.
- **Plan binding is an input.** The row says the receipt must equal "the plan binding" without naming where it comes from; the committing harness sends it on the request, because Medulla holds no plan for a run it only sees at commit.
- **Stale.** Completing at or after `planned_at_ms` is stale, and so is completing more than `program.preplan_max_age_ms` before it (a decision-policy knob, default 24 h, never a registry knob).
- **Blob CAS read.** The manifest is read with `engine_manifest_length` in the caller's tenant namespace (absent, other tenant's or damaged reads as unreadable; a zero-length manifest is empty). A read error is surfaced; no Blob CAS means unreadable.
- **Receipt of another tenant** reads as missing, never as a distinct refusal, so a receipt's existence does not leak across tenants.
- Question weights and knobs. A question carries its own `weights` (cosine, reward, prior). The knobs `designation.reward_weight` and `designation.prior_weight` are the ceilings a question's reward and prior weight is clamped to, so a caller can never weigh learned reward or the ontology prior above the registry bound. Both knobs default to 0.15.
- One writer per shard publishes a copy of the shard as the next epoch and swaps it atomically (`ArcSwap`); readers hold an `Arc` of one epoch and never wait for a writer. A change batch is applied all or nothing: a refusal discards the working copy, so no partial write is ever visible. The copy is the cost of one batch, not a rebuild: postings, arena and graph are not recomputed.
- A replaced record takes a new slot and tombstones the old one; tombstoned slots leave the postings at once and leave the arena and graph at compaction, which builds a new generation beside the live one.
- A drained shard (no live record) releases its embedding pin, and a record of another dimension then starts a fresh arena as a new generation.
- Reads cover the asking tenant's shard and the commons shard. A visible shard pinned to another embedding version or dimension refuses the whole read, naming the expected and offered value.
- Vectors are stored L2-normalized; the similarity is the inner product. Pools above `designation.flat_threshold` use the existing `HnswIndex::search_filtered` with the pool as the admit predicate; there is no second ANN.

## Task-plan coverage abstentions and the parameter rule (R134.5, R134.6)

- A coverage failure of a proposer (`NO_SKILL_FOR_SUBTASK`, `NO_SPECIALIST_FOR_SUBTASK`, `EMPTY_SKILL_INDEX`) is an answer, not a malformed request, so the family seals it as a `Family` abstention of `QuestionKind::TaskPlan` with the uncovered subtask in the detail and in one claim premise. Every other planner failure (cycle, bounds, bindings, aggregation) stays a refused request, because the request itself is wrong. `Planned` is the one value `plan_of_request` hands to `seal`; the family's `conclude` re-derives it, as before.
- Every code the planner and its proposers raise is upper snake and is in `TASK_PLAN_REFUSALS`, registered in `FAMILY_TABLES`, so the sealed-record decoder accepts it. Control-step codes keep their existing constants and are not part of this table.
- `PLAN_PARAMETER_CONFLICT` counts proposer parameters (`task_plan`, `decomposition`, `skill_query`); a request with a proposer and any other parameter is `PARAMETER_INVALID`.
- The plan answer still reaches the record through `seal`'s `task_plan` argument. Folding it into a family-owned field on `Executed` waits for the `Executed.family` merge (DECISIONS DE-LOG-READER) so that the struct is edited once.

## R134.7 planner premises
- **Notes beside the plan.** The canonical plan keeps neither the relevance a skill planner chose a task with nor whether the engine chose the aggregation, so the proposer returns them as `PlanNotes` next to the plan (`Planned::Plan(plan, notes)`) and the premises read them. Nothing is added to the stored plan or its digest.
- **Merged and split tasks.** A merged task states the weakest relevance of its members; split parts share their subtask's relevance.
- **Knob premises.** The `TaskPlan` kind emits every knob of the `task_plan.*` / `skill_plan.*` table, as the other families do, rather than tracking which proposer read which.

## R134.15 weighted critical chain (design calls)

- The weight scale is the registry-style decision-policy knob `task_plan.weight_scale` (default 100, [1, 10000]) beside the other `task_plan.*` knobs; the request's pinned policy supplies it, so there is no absent-scale case beyond the default.
- A step's weight is `duration_ms * priority_weight` in `u64`. The path total keeps the raw units (`total_weight_units`); the whole-weight total is the raw total divided by the scale, rounded down. Overflow can only arise from the checked sum, and refuses `CRITICAL_PATH_OVERFLOW` naming the task where it happened.
- The heaviest path per task is kept in canonical order; ties compare the full candidate step sequences (the task appended), which is correct because two best prefixes ending at the same predecessor are never prefixes of one another.
- The chain is optional on `TaskPlan`. `compute_plan_digest` keeps the original domain for plans without a chain, so existing digests do not move, and uses `eg/task-plan/v2` over the body and the chain when present. `CriticalChain.plan_digest` is the digest of the plan without the chain.
- Weights are all-or-none: a plan where any task carries one of the two fields must carry both on every task (`CRITICAL_PATH_WEIGHT_MISSING`).

## R134.11 horizon partition and credit checkpoints (design calls)

- Task plans are evaluate-only and cannot be committed to the decision log, so a checkpoint cannot name a plan record. The checkpoint commit carries the plan and the policy and re-derives the partition from them; this proves the plan revision without a stored plan row and without trusting a caller-supplied partition.
- `horizon.max_steps` and `horizon.credit_ceiling` are decision-policy knobs beside the other `task_plan.*` knobs, read from the request's pinned policy.
- Greedy layering: layers are dependency depths; a horizon closes before the layer that would push it past the knob; a layer wider than the knob forms its own horizon.
- The "missing checkpoint before next launch" check is enforced at the only write path: checkpoint n is stored only after n - 1, so a launcher that reads the latest stored checkpoint can never see a gap.
- `compute_plan_digest` keeps the original domain for a plan with neither a chain nor horizons and uses `eg/task-plan/v2` over both optional fields otherwise. The current-plan publish check compares the derived plan with the served plan after `without_derived`, because the engine, not the publisher, adds the chain and horizons.
## R135.5: program link (decision)
- The program node and its `compiled_from` edge are written in the trace node's graph (an edge cannot cross graphs), as `upsert_node`/`upsert_edge` in one `BatchUpdate`, committed in the async half of `DecisionLog` like the region refresh (DE-R174.9.8). The artifact is stored first and is idempotent, so a retry after a failed graph commit converges. The node is owned by the committing principal so row-level security shows it to its writer.
- `TraceSource` is required on `CompiledProgram`: an engine-recorded run always has its receipt node. The node must be a visible `RunTrace` node whose `run_trace.run_id` is the compiled run; absent and invisible refuse the same way (`PROGRAM_TRACE_UNKNOWN`).
- Stored run answer: `StoredRun::CompiledProgram` carries `program_node`, the graph node id the commit linked, beside the program and the optional reusable pattern. `RunRecord::CompiledProgram.source` changes the `DecisionLog / run_record` wire body, so the wire vectors need the WIRE-REGEN refresh.
- The nightly group `decide/program_lookup` is the one R178.1 registers for the family. It times the lookup of a stored program under the default R178 budgets. The bench crate takes the artifact encoder (`medulla-persistence-records`, already a dev-dependency) to seed the widest program (40 steps, two literals a step) under its run-record key, and the fixture asserts the first served answer is that program, so the group times the hit and never the `NO_PROGRAM` refusal.
- The L3 test (`medulla-server-served-handler-crates/medulla-server-served-handler-tests/src/split_tests/medulla_handler_jobs_work_item_trace_tests.rs`) drives signed dispatch end to end: a public `AddNode` seeds the delegated work item, `ClaimWorkItem` leases it, and `CommitWorkItemResult` carries an extension whose engine-derived fields (outbox id, payload digests) are blank, so the dispatch compiler binds them to the native batch. The read-back uses `GetNodeProperties` on the trace node and `GetEdgesPage` for the `produced` edge. The trace node carries no `node_type` property, so a label scan does not find it; R133.6's served read must read the node by id from the unit's `produced` edge (or the commit must stamp a label as a row of its own).
- R133.6 / R133.8 typed label: the `RunTrace` node a terminal commit stores is stamped with `node_type` `RunTrace` (the orchestration ontology class) and the committing tenant, so `GetNodesByLabel` finds it and the unit's `produced` edge reaches it. The served test uses a fence the lease does not hold (not a lower one) for the fenced case, because a first claim holds fence 1 and fence 0 is refused by bundle validation before the lease check.
- R133.7.1/R133.7.2: the snapshot checks live in `medulla-decision-types` (`recursive_trace.rs`); `medulla-result-types` cannot see them, so the decode and `validate_snapshot` run in the work store's commit path, as for the run trace. A recursive node's `ReceiptNodeKind::RecursiveTraceNode` receipt is bound to the bundle by the identity checks every receipt passes; it is an extra node, not one the bundle names, so `receipt_node_kind_matches_bundle` accepts it. A node of another snapshot or with a link that is not mutual refuses `TRACE_INCOMPLETE_ANCESTRY`; the three trace codes are registered `ServerErrorCode` variants routed for `CommitWorkItemResult`. The `RecursiveTraceNode` ontology class is a subclass of `RunTrace` in `orchestration-v1.ttl`.
- R133.7.3: the critique read is a native WorkItem-family read (`WorkItemRead::TraceCritique`, `Method::TraceCritique` in the coordination domain), not a new handler under `src/server/handlers`: it needs the redb snapshot and the verified-tenant rule every typed read already has. `kind` (code_run, sub_call, intermediate) is a field of `RecursiveTraceNode` so the `kinds` filter has something to select on. The query carries `tenant` (equal to the carrier tenant) like every typed read. The walk, cursor and checks are pure (`read_critique`); the store only supplies a tenant-bound node lookup, so a foreign root and a missing root are the same refusal (no existence leak). The cursor binds snapshot id, revision, root and kind filter; any other read presents it as `TRACE_STALE_CURSOR`. Content authority is the verified scope `trace:read-content`, resolved at the route and passed in; the method gate is `trace:read`. The page limit is the registry knob `trace.critique_page_limit`. The ancestry lists each non-selected ancestor once in node-id order with structural fields only, so ancestry never carries protected content.
## Package family sources, knobs and certificate refusal (R137.9)
- Sources: the package question declares its candidates, so the executor reads the cited sources from the graph the `source_graph` param names, opened through the one graph access check and row-level filter (`stat_support::filtered_view`), exactly as `harness_contrast` reads its evidence. A source absent from that view is indistinguishable from a stale one and refuses `CONTEXT_PACKAGE_STALE_SOURCE`. The check is built here because R137.9's cross-tenant proof needs it; R137.10 still owns the remaining refusals (`NONE_ADMISSIBLE`, `WORK_EXHAUSTED` with incumbent and bound) and the abstention reason.
- Knobs: `context.solver_node_budget` and `context.value_floor_micro_per_token` are decision-policy knobs appended at the end of `knob_families/context.rs` (indexes are positional), per DE-R059.1-KNOBS. The request fields are kept for the wire shape but must equal the policy-resolved values; there is no silent override.
- Certificate refusal: `select_with` takes the solver so one kernel serves both the served family and a test that swaps in a corrupting solver. A verify error or any certificate that is not a proven optimum is `CONTEXT_PACKAGE_CERTIFICATE_UNACCEPTABLE`; the code joins the family `REFUSALS` table and the `ContextCompile` error routing. The test-only override is keyed by question id so parallel tests do not interfere.

## R137.10: package abstentions

- An empty certified selection and a spent node budget are abstentions, not request refusals: the family answers an evaluate-only `Abstained` outcome with the registered `AbstainReason::Family` reason (`CONTEXT_PACKAGE_NONE_ADMISSIBLE`, `CONTEXT_PACKAGE_WORK_EXHAUSTED`). Both join `context_package::REFUSALS` so the one registered-code check covers them.
- A spent budget is decided by the independent verifier, not by the solver's own status: `verify` returns `Unresolved { incumbent, lower_bound }` for a budget-exhausted certificate and the kernel reports exactly those verified numbers. The abstention adds `AbstainReason::BudgetExhausted` after the family reason; its incumbent is the verified objective as a canonical scalar string (absent when no package was found), and an unproven lower bound is reported as the least `Scalar`, a bound every objective satisfies, never as an invented tight number.
- `ContextCompile` calls the same kernel, so it reports `CONTEXT_PACKAGE_WORK_EXHAUSTED` (registered in its routing list) instead of mislabeling a spent budget as a certificate failure.
- The exhausted-budget tests drive the real solver under a smaller node budget through the family's test-only solver override, over a near-tied pool whose proof needs a large tree.

## R137.11: package evidence

- The package family seals its evidence as `family_premises` at conclude time and the one `premises` hook seals them with the policy digest, the same mechanism the instruction-disclosure family uses; nothing is added to the shared `Executed` struct.
- Totals (`total_tokens`, `total_cost_micro`, `total_latency_ms`) are recomputed in the family from the chosen candidates with checked arithmetic; the kernel's own totals are not read, and a rate the request never stated renders `unknown`. A sum that overflows refuses `PARAMETER_INVALID`.
- Certificate-backed premises (capacity, model digest, certificate digest and status, totals) carry class Proof with the certificate digest as their observation; request measurements (universe, tokenizer, budget) carry class Claim; the objective and solver version are definitions.
- The sealed answer stays `EvidenceClass::Proof` under R137.9 (a verified zero-gap optimum); the Claim premises describe the request's measurements, they do not weaken a proven optimum of the question asked.

## R137.16: remaining-token bound (design calls)

- The bound is applied before the exact solve by tightening the package's caller ceiling to `min(supplied, floor(remaining * band_fraction))`, so the one package kernel and its certificate stay the only selection path; the family never post-filters a solved package.
- The complexity band is a measured fact read from the task-class node in the caller's row-level filtered `source_graph` view (a node naming another tenant is not read). A class with no `complexityBand`, or a value that is not `low`, `medium` or `high`, abstains with `AbstainReason::UnknownFact`; it is never defaulted.
- A request that names a `task_class` without `remaining` refuses `PARAMETER_INVALID`: a band has nothing to scale.
- The band fractions are decision-policy knobs (DE-R059.1-KNOBS), not registry knobs, because a decision reads them to choose its answer.
- R137.12 (the Python served proof): a rejected certificate cannot be reached from served input, because no served operation accepts a certificate from the caller and a served build always runs the real solver. The case is proven below the wire: L2 `select_with_refuses_a_corrupted_certificate` against the independent verifier and L3 `corrupted_certificate_is_refused` through the family. The L3 solver replacement table is compiled only under `cfg(test)`; there is no test-only cargo feature and the served-test build is plain `full`.

## R134.12.1 verdict dataset for the ladder head (design calls)
`DecisionFit` gains one dataset source, `PairedVerdicts`, beside `Inline` and `Logged`: it reads the tenant's `run_record/paired_verdict/` rows and joins each to its ladder decision to recover the arm and baseline rungs and the decision time. A verdict whose decision is gone or is not a ladder decision cannot become an item and is skipped. Each item has two candidates (the arm rung and the baseline), the `[width, depth]` features in Q32 (the columns `head_score` reads; the feature schema must name exactly those), and a gold label of the winner (both rungs on a tie). The labels come from caller-measured outcome digests, not an independent gold authority, so the dataset is marked synthetic as every caller-authored set is, and the gold label source is `SyntheticConstruction`. A full-label fit pins the set by the digest of the resolved dataset, the same rule as an inline set; because the caller does not submit these rows, a mismatching pin is refused with a detail that names the digest the stored verdicts hash to. The head's lineage is `training_records_digest`, the digest of the admitted verdict items, so a new verdict changes it.

## R134.14 branch outcome fusion (design calls)

- The record, receipt and `fuse_branches` live in `medulla-decision-types` (`branch_fusion.rs`), not in the outcome-types crate: the `RunRecord` wire enum that stores them is in decision-types and cannot depend upward.
- Records are written through the existing `RunRecord` commit (two new variants), never by `Decide`. `fusion_position` is empty as written and assigned by the fusion, so a stored record never disagrees with a later fusion order; a pre-assigned position is refused.
- Invalid input refuses (DE-REFUSE-VS-ABSTAIN): every code in the row is a typed refusal; a missing record, a twice-planned branch, a changed input and an absent policy all refuse and record nothing.
- Another tenant's record is never read because the family reads only the caller's tenant artifact keys; it is therefore `BRANCH_MISSING` there.
- `BranchOutcome` now concludes through its own family, so it leaves the shared-matrix kinds list in `registry_tests.rs`.

## R148.5: command config premises

Decision: the premises are named as the row states and the family's one `premises` hook seals them. A premise's
subject is a static name in the family's premise list, so the per-rule validation premises are listed under one
internal subject (`command_config.validation`, fact `<rule>=<type>`) and the hook names each sealed premise
`command_config.validation:<rule>`; no second premise type and no change to the shared premise struct. A rule is a
schema field: the build refuses a setting the schema does not name, a wrong type and a missing setting, so a
successful build applied one presence-and-type rule per schema field. `settings_hash` is the SHA-256 of the mode's
settings map as canonical JSON (a map ordered by key); `config_digest` is the digest the built config carries
(domain-separated), so the two differ and a reader can check either.
## Squash fix of the runtime-quota/trace/package chain (w476)

The parked chain that carried the run trace, recursive trace read, runtime quota, criterion review and package family rows conflicted with the integrated train and with a sibling park of the same quota and criterion-review families. Decision: build on the sibling park (which already holds the runtime quota, criterion review and generated-code admission families), and add only the rows it lacks: the terminal-commit run trace and its proofs (R133.6, R133.8), the recursive trace store and authorized read (R133.7 family), the package family wiring, refusals and premises (R137.9, R137.10, R137.11) and the generated-code admission rollup (R138.100, proven by the existing root slice test). Every question-kind registry and refusal table keeps all kinds; the package family reads its sources through the same filtered graph view as the other served-view families.
## Fan-out aggregation, delegation admission, answer ranking (R134.100, R134.102, R134.106)
- The answer-ranking request types moved down to `medulla-decision-types` (`answer_ranking_request.rs`), because `TypedValue::AnswerRanking` lives in that crate and the outcome crate depends on it. The ranking, its refusals and premises stay in the outcome crate; no re-export (DE-R176-LOADSET-TYPES precedent). The ranking refusal codes were already registered in `codes::FOLDED`, so the family adds no table entry.
- Fan-out aggregation: the request carries the plan's `aggregation` next to `plan_digest`, because the family applies the plan's already-selected operator and has no other source for it. `FANOUT_PLAN_MISMATCH` covers a malformed plan digest and a reducer that does not match the operator. Receipt visibility is checked in the view hook (`fanout_view`) before the operator runs, so the family body stays a pure function of the request and a committed record replays. A foreign, hidden and missing receipt return the same `FANOUT_CHILD_UNKNOWN` text (NO-EXISTENCE-LEAK). Aggregate refusals are typed abstentions; only the receipt-visibility refusal is a `PARAMETER_INVALID` wire error carrying the code, as the quota ceiling is. The aggregate digest is recomputable from the recorded `fanout_entry` premises, the operator and the plan digest.
- Delegation admission: thresholds are decision-policy knobs (`delegation.min_samples`, `delegation.max_age`, `delegation.quality_threshold`; DE-R059.1-KNOBS), resolved from the request's pinned policy. `metric_id` must be `success` because the decision log records one outcome metric. The class is the logged question id. The family reads through the tenant-level reader (no principal), so a principal-private record never counts and another tenant's rows are not under the store prefix. Evaluations by the principal that decided the record and censored evaluations are not counted. `threshold_q32` is rounded up to millionths and may only raise the knob.
- Not built in this change: R133.8 (terminal commit writes the run trace). It needs the receipt-property map (binding fields flattened beside the trace fields) reconciled with `RunTraceRecord`, and `RunTraceRecord` moved below `medulla-result-types`; it is queued as a continuation.

## Summary-only child returns and designated coordinator (R134.10, R134.101)

- `FanoutBudget` and the plan are optional request fields, so the R134.100 aggregation keeps its proof. A request with a budget requires every ok child to return a summary of kind `summary`; a failed child still names a gap and needs no summary. The checks run in task order after the child accounting: raw return, tokenizer mismatch, oversized child, then the checked `u64` total against `min(max_summary_tokens or the knob, parent_remaining_tokens)`.
- `fanout.max_child_summary_tokens` and `fanout.max_summary_tokens` are decision-policy knobs in `knob_families/fanout.rs`, read from the pinned policy (DE-R059.1-KNOBS), and sealed as the premise `fanout.knobs:`.
- The coordinator is the plan's output task. To bind a delivery to a plan, the request carries the proposal; the engine derives the plan, compares its digest with `plan_digest` and requires the expected children to be the tasks other than the output task. A plan with a declaration keeps one output sink; the declaration is covered by `plan_digest` only when present, so existing plan digests are unchanged.
- The readback check reads the stored node's `digest` through the caller's row-level filter; a missing, foreign or hidden node and a different digest give the same refusal, so it never confirms a row exists.
## Run adjustment and path preference refusals and evidence (R158.4, R158.5, R159.4, R159.5)

- Both families keep their `REFUSALS` table beside the types they refuse over (`run_adjustment.rs`, `path_success.rs` in the types crate) because `codes::FAMILY_TABLES` lives below the decision plane and cannot name a table in the family crate. Row text names that location.
- Path elimination is classified from the caller's own labels: no label is `PATH_UNMEASURED`; the newest label older than the window start is `PATH_WINDOW_STALE`; fewer in-window attempts than `path.min_samples` (or no aggregate row) is `PATH_OUTCOME_MISSING`. When nothing is ranked and a path was eliminated, the answer abstains with the first eliminated code in `path_id` order; when every measured path is only skipped by the failure rule the answer stays an empty advisory.
- Elimination premises are class `Proof` (a checkable rule over the evidence); evidence premises are `Observation` citing the latest evaluation id, so the record class is `Observation`.
- `recent_labels` is the one label read; `recent_evaluations` maps it, so the skip rule and the evidence share the label rule.
- `knob:width.*` and `knob:path.*` premises are sealed through the shared knob-premise table in `stat_decide.rs`.

## R158.6/R159.6: served proofs of run adjustment and path preference (decision)
At the default thresholds one errored run in a 20-run window (5%) is above `width.error_hi` (2%), so the widening case of R158.6 pins a decision policy that tolerates it (`width.error_lo` 6%, `width.error_hi` 20%); the pin goes through the same policy-knob path the family reads. Both served tests use the loopback engine, and each seeds under a unique partition or connector so the shared session store never mixes runs. R159.6 needs two callers: the decider commits the exploring decision naming the evaluator's persistence id (`sha256` of its principal), and the evaluator, a second verified agent, records each outcome.
## R134.110.6 served proof of one tool ranking (design calls)

- The Python wire builder for the typed `tool_assignment` parameter is `tool_assignment_request` in `medulla/decision_client.py`, beside `task_plan_request`. It asks the question over the library candidate source for kind `tool` and carries the request body in the typed param; the embedding is Q32 integers.
- The served test publishes real `Tool` facts (`schema_tokens`, `effect`) and `name`/`server_id` attributes, because the tool index skips a tool that declares no schema size. The role is a published `Toolset` whose `requires` list names its tools.
- "Same order for both callers" is proven by two principals of one tenant (the session client and a second client with a different principal). The order is also compared with the `tool_rank` premises sealed in the record, so the answer equals the sealed ranking.
- The caller on the Arbora side (ARBORA-OPS-R866) is another repository's row; the shared operation is the one this test calls.
## R133.8: run trace receipt and produced link (decision)
- The receipt node keeps the identity bindings every terminal receipt carries (they are checked against the bundle) and nests the typed record under the key `run_trace`; the record has `deny_unknown_fields`, so it cannot share the top-level map. The decode lives in the work store (`medulla-result-types` cannot depend on `medulla-decision-types`) and runs before any write, so `RUN_TRACE_INVALID` changes no state. The code is registered in `ServerErrorCode` and routed for `CommitWorkItemResult`.
- The work item row is the execution unit's graph node. `medulla_durable::project` supplies the edge type and target; the edge is written from the work item id, not from the projected `<unit label>:<ref>` id, which names no stored node.
- The L2 tests run in `medulla-work-store` through its `test_shard` harness (`apply` drives the production row dispatch), so they stay at the named path.
- The L3 test (`medulla-server-served-handler-crates/medulla-server-served-handler-tests/src/split_tests/medulla_handler_jobs_work_item_trace_tests.rs`) drives signed dispatch end to end: a public `AddNode` seeds the delegated work item, `ClaimWorkItem` leases it, and `CommitWorkItemResult` carries an extension whose engine-derived fields (outbox id, payload digests) are blank, so the dispatch compiler binds them to the native batch. The read-back uses `GetNodeProperties` on the trace node and `GetEdgesPage` for the `produced` edge. The trace node carries no `node_type` property, so a label scan does not find it; R133.6's served read must read the node by id from the unit's `produced` edge (or the commit must stamp a label as a row of its own).
- R133.6 / R133.8 typed label: the `RunTrace` node a terminal commit stores is stamped with `node_type` `RunTrace` (the orchestration ontology class) and the committing tenant, so `GetNodesByLabel` finds it and the unit's `produced` edge reaches it. The served test uses a fence the lease does not hold (not a lower one) for the fenced case, because a first claim holds fence 1 and fence 0 is refused by bundle validation before the lease check.
- R133.7.1/R133.7.2: the snapshot checks live in `medulla-decision-types` (`recursive_trace.rs`); `medulla-result-types` cannot see them, so the decode and `validate_snapshot` run in the work store's commit path, as for the run trace. A recursive node's `ReceiptNodeKind::RecursiveTraceNode` receipt is bound to the bundle by the identity checks every receipt passes; it is an extra node, not one the bundle names, so `receipt_node_kind_matches_bundle` accepts it. A node of another snapshot or with a link that is not mutual refuses `TRACE_INCOMPLETE_ANCESTRY`; the three trace codes are registered `ServerErrorCode` variants routed for `CommitWorkItemResult`. The `RecursiveTraceNode` ontology class is a subclass of `RunTrace` in `orchestration-v1.ttl`.
- R139.3: the plan is derived in `decide_blocking`, after the candidates and the policy are resolved, by `family::comparative_analysis::plan`, and sealed as `record.answer` (the `task_plan` precedent). No hook is added to `DecisionFamily` and `Executed` gains no field: the one hook that sees the visible entries (`refine`) does not see the policy, and `conclude` sees the policy but not the entries, so the plan needs neither.
- R139.3: candidates come from the agent library (`CandidateSource::AgentLibrary`), the only source that carries a per-candidate revision (`entry_revision`). An invisible, missing or duplicate candidate id refuses with `COMPARATIVE_CANDIDATE_INVALID` (one code for another tenant's row and a row that does not exist, NO-EXISTENCE-LEAK); a revision that differs from `entry_revision` refuses `COMPARATIVE_STALE_INPUT`. Both ride `PARAMETER_INVALID` with the registered code first in the detail, as the runtime-quota family does.
- R139.3: the engine has no model path on the `Decide` route. The served tests hold a recording `ModelTransport` (a `medulla-program` dev-dependency of `medulla-handler-decide`) and assert it received zero calls, next to the plan's discovery budget of zero.
## DE-R141.100: memory rewrite kernel calls
The kernel is pure over `(proposal, knobs, stored_head_revision)`; the `DecisionEval` authority (R141.102) reads the stored head and the policy knobs and passes them in, so the stale-revision refusal needs no store inside the kernel. Fidelity and efficiency are integer arithmetic (`round_half_even` over `u128`); the knobs are millionths and the stored Q4 values are tenthousandths, compared as `q4 * 100` against the knob. `history` holds at most 50 entries (a bounded vector, refused at decode) and its digest is recomputed over the entries; a missing or mismatching digest is `MEMORY_HISTORY_MISSING`, the one history refusal. `memory_rewrite.max_degradations = 0` is inside the knob range and, read literally ("at least 0 of the last N"), always triggers the degradation rule, which makes every rewrite a discard; that is the meaning of zero tolerance, not a disabled rule. The metric table holds the one specified metric and its specification digest. The receipt digest is SHA-256 over the whole evaluation with the digest cleared, through the one decision digest scheme without its `sha256:` prefix.

## DE-R138.7: where the red-team records live
The row named the records of `medulla-decision-outcome-types` as the decode target of a validator in `medulla-agent-types`, but the outcome crate depends on the agent crate, so the validator could not reach them. The three records (`RedTeamAttack`, `RedTeamTransform`, `RedTeamScorer`) are component bodies, so they move down to `medulla-agent-types` beside `AgentComponentKind` (no re-export; the outcome crate imports them). A component body travels as attributes, as `GuardrailRule` does; decoding goes through one serde path with `deny_unknown_fields`, so an unknown attribute is refused by the record itself. The three kinds publish under `agent:component-write` and map to no primitive class.
- R138.3/R138.4: the probe verdict reads the attack, transform and scorer components itself in `conclude` through `library_candidates` (the one library read), because the declared candidates are the scorer results and carry no library entries. A tenant therefore sees only its own red-team components; another tenant's scorers never judge its probe. A request with no selected scorer abstains `NO_SCORER_FOR_CATEGORY` before any result is checked, so the abstention never confirms that another tenant's scorer exists. A declared question needs at least one option, so a scorer with no declared result has no score and counts as `inconclusive`. The knobs are `Fixed` decision-policy flags (DE-R059.1-KNOBS), read through `RedTeamPolicy::from_policy`.
- R138.3: the unit of the score is per mille carried as a Q32 fraction of 1.0 and read back rounded to nearest, so a caller's 700 per mille survives the fixed-point round trip.

## R138.5 probe verdict evidence (design calls)

- Family premises carry the subject `probe_verdict`; the scorer name lives in the fact (`scorer:<id>;score_permille=<n|missing>;threshold_permille=<n>`) because a premise subject is a static name. The attack and each transform are `Definition` premises (`attack:<id>`, `transform:<id>`) bound to their publication digest. The family declares `EvidenceClass::Claim`, the weakest class of its premises, and joins the `red_team.*` knob table to the R179.5 knob premises.
- The test lives in `probe_verdict_tests.rs` beside the family's other tests; the stale `red_team_tests.rs` path in test-spec.md was corrected.
- The package family seals its evidence as `family_premises` at conclude time and the one `premises` hook seals them with the policy digest, the same mechanism the instruction-disclosure family uses; nothing is added to the shared `Executed` struct.
- Totals (`total_tokens`, `total_cost_micro`, `total_latency_ms`) are recomputed in the family from the chosen candidates with checked arithmetic; the kernel's own totals are not read, and a rate the request never stated renders `unknown`. A sum that overflows refuses `PARAMETER_INVALID`.
- Certificate-backed premises (capacity, model digest, certificate digest and status, totals) carry class Proof with the certificate digest as their observation; request measurements (universe, tokenizer, budget) carry class Claim; the objective and solver version are definitions.
- The sealed answer stays `EvidenceClass::Proof` under R137.9 (a verified zero-gap optimum); the Claim premises describe the request's measurements, they do not weaken a proven optimum of the question asked.
## R139.4 and R139.5 comparative refusals and evidence (design calls)

- `COMPARATIVE_OVER_LIMIT` is raised when the request is decoded: the `candidates` field keeps its `BoundedVec<_, 64>` type (R139.1) and a custom deserializer refuses a longer list with the registered code in the error text, the same way `top_k` refuses `TOP_K_OUT_OF_RANGE`. The wire bound stays 64, so the R139.1 round-trip test is unchanged.
- `COMPARATIVE_STALE_INPUT` is raised for a candidate whose revision differs from the visible entry. The space, query vector and result digests are caller-supplied pins that no store holds, so there is no visible state to compare them with; the engine binds them into the plan digest and the premises instead.
- The bound inputs are sealed as `Claim` premises with `Request` provenance in plan order; scores and importances render as decimal millionths. The `comparative.*` knobs join the R179.5 knob premises.
## DE-R156.2: how a skill draft's branches and error handlers compile
A draft step has several labelled outgoing edges and an `on_error` handler; `ProgramStep` (R135.1) had one `next`. The program gains `ProgramStep.edges` (`ProgramEdge{label,to}`, omitted from the wire when empty, so a straight-line program's digest is unchanged) rather than a second program type. `next` stays the first declared edge's target, so a reader that follows only `next` walks the main path. `on_error` becomes an edge labelled `error` after the declared edges. A skill-compiled program has no source run, so `CompiledProgram.source_run_id` is `Option<String>` and is omitted when absent (nothing read it before). `compile_skill_workflow` lives in `medulla-decision-plan`, which now depends on `medulla-decision-types` and `medulla-types`; it returns a typed `SkillCompileError`, and the served refusal codes are mapped by the family (R156.4).

## R141.102: where the stored head is read and which policy resolves
The rewrite proposal names the graph that holds the record's snapshot head (`graph`) and the `DecisionPolicyRef` that resolves its policy (`policy_ref`); `policy` stays the digest and must equal the resolved policy's digest, so the proposal is pinned to the exact policy whose `memory_rewrite.*` knobs decide it. `DecisionEval` carries no graph of its own, so the proposal names it, and the handler reads it through the ordinary read ACL (`topology_read::graph_core`). An unknown record, an unreadable graph and a head of another revision all answer `MEMORY_REVISION_STALE` (DECISIONS NO-EXISTENCE-LEAK). The head is read before the blocking job closure because the graph registry is behind an async lock; `submit_job` still owns idempotency, so a repeated key with new content is `IDEMPOTENCY_CONFLICT` and the same content replays the stored job. The benchmark reads no head: its receipt pins the baseline and candidate revisions and digests, and the R141.104 gate checks them against the head at mutation time. Both jobs write only the decision job row; a receipt never changes memory.
## Serving, process and ingest families (MEDULLA-DECISION-ENGINE-R819, MEDULLA-DECISION-ENGINE-R820, MEDULLA-DECISION-ENGINE-R826)

- Each family keeps its closed rule, knobs and refusal table in `medulla-decision-types` (one module per question kind) and its parameter reading in `family/<kind>.rs`; the served test drives `Method::Decide`.
- Coded refusals (`TECHNIQUE_*`, `LIVENESS_*`) are wire refusals of the form `CODE: detail`, because the row names them refusals of an invalid request (DE-REFUSE-VS-ABSTAIN); nothing is recorded for them.
- Process remediation judges liveness at the engine clock. Staleness needs a tunable, so `process.evidence_max_age` is a decision-policy knob (DE-R059.1-KNOBS).
- Answers are advisory, so the record's evidence class is the generic Claim cap (DE-ADVISORY-CLASS-CAP); the request-supplied evidence enters as Claim premises.
- Ingest shortfall funds goals by cost per paper without division (cross-multiplied in 128 bits); the throughput window enters the record as a premise.

## Capacity proposal verdict (R824)

- The ledger observation (unit, headroom, epoch) is read by the engine in `stat_capacity::with_read`, the same pre-read seam topology and placement use, and filled into one `observation` param. A caller-supplied observation is refused so observed facts are never a claim.
- The cell read is the proposal's `resource_class_iri`, at `Orchestration` priority: a capacity change is governance work, not background ingestion, so it may spend what orchestration may.
- A refusal code is a decided verdict (`refuse:<CODE>`) sealed in the record, because the proposal itself is well formed and answerable; only an unreadable request refuses on the wire.

## Corpus from score rows (R813.2)

- The corpus builder is a pure function over typed `ScoreRow`s under a caller-bound `CorpusPolicy`; it writes nothing. A value outside its declared range is refused rather than clamped, so a bad score row never trains silently.
- Every grader kind may train. Only kinds whose `decides_promotion()` holds, on a held-out split, count as promotion evidence (R804.4), reported in `promotion_deciding`.
- The job path stages the built corpus; the served end-to-end proof is the root slice test of the R813 rollup, which lands with the rollup.

## System-prompt selection (R814.2)

- `prompt_candidate.min_match_ratio` is a decision-policy knob (DE-R059.1-KNOBS), so it sits in the decision-types knob families and the selector takes its resolved value as a parameter; the selector reads no policy itself.
- The legality test is exact integer arithmetic (`matched * 1_000_000 >= min * required`), never a rounded Q32 ratio, so a boundary ratio is never lost to rounding. Only the score uses Q32.
- Only system-role candidates are considered; task and template prompts stay tool guidance. The served L3 journey through `AgentAssemble` is the root slice test of the R814 rollup.

## Packaged prompt blueprint (R814.8)

- The check runs in the pack import validator for every Prompt entry whose body is bounded JSON, and reports through the pack's own violation list as `PROMPT_BLUEPRINT_INVALID` (a `PackViolationCode`). The detail lists `path (rule)` pairs and never a value.
- `extends` resolves against the Prompt entries of the same pack, so import stays a pure function of the archive; a later row may widen it to registered candidates when R814.1 stores them.
- Hard cutover: the synthetic pack generator's prompt body is now blueprint-shaped, so pack digests pinned in synthetic-pack tests need the wire-vector refresh (WIRE-REGEN).

## R813.2 score rows are read by the engine at submit

`OptimizationRequest.score_source` names a graph only. At submit the engine reads the verified caller's visible `:Score` nodes (label `Score`, edge `scoresRun` to the run, properties `value`, `range_min`, `range_max`, `grader_kind`, `author`, `split`, `observed_output`) on the caller's `project_core` projection, stamps the corpus snapshot version from the graph version, and builds the corpus through `corpus_from_scores`. A request that names a source carries no examples. An unknown graph and a graph the caller cannot read refuse with the same text. A graph holding more scores than a corpus carries refuses rather than truncating. R813.3 still owns the ontology property declarations for `:Score` and its ingest-then-submit proof; R813.4 owns the registered refusal codes (the read uses `SCORE_*` text prefixes until then).


## R816 observation state: tenant key, expiry window, one refusal envelope

The record key is `(tenant, run_id, source, frame, revision)` and the tenant is the verified request tenant: `Put` takes an `ObservationInput` with no tenant field and the server stores `ObservationRecord.tenant_id`. `Put` routes through the staged gateway as one `AddNode` upsert; a repeat of the identical record is accepted unchanged, a different record at an existing key is `PARAMETER_INVALID` (a revision is immutable). `expires_at_ms` must lie within 24 hours either side of `authoritative_now_ms`, so a recently expired record is storable and reads `VISUAL_STATE_STALE`. A key the caller's tenant never stored, including one another tenant stored, answers `VISUAL_STATE_CROSS_TENANT`, so a read never reveals another tenant's activity. The scope is `observation:state`. The Python client sends the method by name.
- The Python wire builder for the typed `tool_assignment` parameter is `tool_assignment_request` in `medulla/decision_client.py`, beside `task_plan_request`. It asks the question over the library candidate source for kind `tool` and carries the request body in the typed param; the embedding is Q32 integers.
- The served test publishes real `Tool` facts (`schema_tokens`, `effect`) and `name`/`server_id` attributes, because the tool index skips a tool that declares no schema size. The role is a published `Toolset` whose `requires` list names its tools.
- "Same order for both callers" is proven by two principals of one tenant (the session client and a second client with a different principal). The order is also compared with the `tool_rank` premises sealed in the record, so the answer equals the sealed ranking.
- The caller on the Arbora side (ARBORA-OPS-R866) is another repository's row; the shared operation is the one this test calls.
## DE-R818: probe selection ranks by named goal words
The row says the statistical head ranks the legal options, but a catalog of attack and transform components has no fitted head and no outcome history to fit one on. The family therefore ranks deterministically: legal entries by how many words of the goal their own text names, ties by id, attacks before transforms, capped at the registry knob `red_team.max_probes` (already declared in `knob_config.rs`, so no policy knob is added). A transform record carries only a `kind`, never a category, so it applies to any attack and is legal once an attack is. The family reads the catalog through `library_candidates` keyed by the verified tenant, so another tenant's attacks never appear. A goal that selects no attack refuses `NO_CATALOG_ENTRY_SELECTED`; the refusal is the row's, not an abstention (DE-REFUSE-VS-ABSTAIN: follow the row text).
## Capability reward persistence (R172.5.1)
Decision: the learned reward is one `capability_reward` owner table of the Agent Library layout, keyed `(tenant, entity)`, written through the Agent Library control-plane write path (the mutation kernel) so a reward is durable, replicated with the owner file and survives restart. A write that carries an older `updated_revision` than the stored row is refused `CAPABILITY_REWARD_STALE`, so a durable reward is never replaced by a staler one. The layout change goes through the offline upgrade registry: `AGENT_LIBRARY_BEFORE_CAPABILITY_REWARD` is a declared predecessor with its frozen digest, an ordinary open of that layout refuses by name, and `store-upgrade` keeps every row and creates the table empty. The older pre-MCP-catalog upgrade ends at the current layout, so it creates the reward table too.

## Capability designation through Decide (R172.7, R172.8)
- The designation question is one typed parameter, `DesignationAsk` (the question and the graph whose composed schema holds the capability classes), beside one declared candidate named by the question id. The shared ladder is not used: the family concludes from the resident index and seals `FamilyAnswer::CapabilityDesignation`.
- The server reads the shared index handle and the subclass closure before the blocking stage, in `stat_decide::serve`, exactly as the topology read does, and passes them through `ExecutionContext.designation`. The closure is the transitive subsumer map of the OWL completion over the graph's composed schema sources, at the composed schema digest. A closure that cannot be read is carried as an error and refuses a question with required capabilities `DESIGNATION_CAPABILITY_SCHEMA_UNAVAILABLE`; the engine never matches capabilities by literal text instead.
- The index is one `Arc<CapabilityIndex>` in the `ServerState.capability_index` slot, created on first use under the engine-default shard limits. The feed that keeps it current is R172.7.2.
- Rewards are read from the durable `capability_reward` table for the asking tenant, so a reward the question did not write still ranks.
- A zero-norm query vector has no direction and is refused `DESIGNATION_EMPTY_QUERY_VECTOR`. A visible shard above the pinned policy's `designation.max_records_per_shard` refuses `DESIGNATION_INDEX_CAPACITY_EXCEEDED`: the policy bounds the pool one question reads.
- A record carries an optional `PackOrigin` (connector, binding revision, pack digest, entry digest). A record without it has no provenance marker, so its evidence class is `Observation`: its premises are observations of the index at an epoch and definitions of the schema and knobs. A designation that rests on a pack record carries a `target_designation:` premise of class `Claim` with `ConnectorPack` provenance, and the sealed record is then a `Claim` (pack facts are claims of the connector).
- A target-class question reads every live record of the visible shards before the cut to `k` (the target filter applies first), because a target is not an indexed posting. A record matches a target when a class it applies to or executes is the target or a subclass of it, by the shortest `rdfs:subClassOf` path (smallest class IRI on a tie); with several targets a record matches when it reaches any one.
- A target class is known when the composed schema declares it (the classification keys, including classes with no subclass edge). An unknown one refuses `DESIGNATION_UNKNOWN_TARGET_CLASS`; a known one no visible record reaches abstains `DESIGNATION_NO_DESIGNATED_COMPONENT` naming the first such class.
- A pack revision is stale when a matched record's binding revision is below the newest binding revision any visible record holds for the same connector. The index is the only source, so the check reads no extra store; the question refuses `DESIGNATION_STALE_PACK_REVISION` naming the component.

## DE-R172.7.2: the capability feed embeds under the active generation
The feed (`crates/medulla-handler-decide/src/decide/capability_feed.rs`) embeds records with the configured embedder under the commons graph's declared embedding space. It refuses `EMBEDDING_UNAVAILABLE` and indexes nothing when no space is declared; it never writes a zero vector. Pack surface facts travel on their own outbox topic, left by the applied projection in the same commit, so the feed needs no crate dependency on the admin handler.

## DE-R172.12.3: where the projection-to-index proof is hosted
The handler crates `medulla-handler-admin` (pack import and projection) and `medulla-handler-decide` (capability feed) are siblings, so the L3 test `projection_commit_upserts_pack_records` is hosted in `medulla-server-served-tests`, which links both (DECISIONS FQ-R707.6: a test moves to a crate that can host it, never down a level). It imports a pack through the signed `ConnectorPack` dispatch, sweeps the projection worker and the feed as their spawned loops do, and reads the shared index. The projection stays a commit in `medulla-handler-admin` that leaves a surface outbox row; the seam is that row.

## DE-R172.12.6: the commons active generation and its served read
A logical graph resolves to one generation graph: the target of its generation pointer, or itself while no pointer has moved. That graph's declared embedding space is the space of the logical graph. `stat_generation_space::active_space` is the one resolution; the capability feed (`capability_feed::active_generation`) and the served read `DecisionLog.generation_space` both use it, so the feed and a Python caller embed into the same space. A generation cycle declares the shadow graph's space (`model_space(model_ref)`, pinned from the model id, revision and dimension) when the shadow graph declares none, so a passing cycle always leaves an active generation with a space. `generation_space` also returns `model_space_digest` for an asked model: the digest a cycle's evaluation must name as `shadow_space`.

- R176.2 (load set merge): the merge is pure over `LoadComponent` (id, kind, score, capabilities, pack) and `AgentCandidate` (agent, prompt, model profile, used tools, held skills); the family builds them from capability designations (kind read from the index record, so `DesignatedCapability` and the sealed record layout do not change) and from the graph's `:orchestrationUsesTool`, `:hasPrompt`, `:usesModel` and `:hasSkill` triples. A load-set question carries `graph` and `embedding_version` because designation reads a schema closure and an embedding space; the caller supplies the job embedding in the commons space it reads through `DecisionLog.generation_space`.
## Serving the load set (R176.3 to R176.5)
- `LoadSetQuestion`, `LoadSetAnswer` and `AgentStart` live in `medulla-decision-types` (`decision/load_set.rs`): the typed decision value (`TypedValue::LoadSet`) and the family answer (`FamilyAnswer::LoadSet`) carry them, and `medulla-decision-outcome-types` depends on `medulla-decision-types`. The merge stays in the outcome crate and imports the types; there is no re-export.
- The family asks the capability designation read once per required capability (`k = load_set.per_capability_k`) and once over the whole job (`k = max_tools`, at most the designation bound of 64 per read), all over the job embedding in the embedding space the question names. A load set ranks by the embedding, so a question with no `job_embedding` or no `embedding_version` is `PARAMETER_INVALID`; a served caller embeds the job in the commons space it reads through `DecisionLog.generation_space`. Reward weight is the registry ceiling `designation.reward_weight_q32`, prior weight zero.
- A record's kind (tool, skill) comes from the resident index record, never from a new field of the sealed `DesignatedCapability` layout.
- Agents are read from the question graph behind the ordinary read ACL: every subject that names a prompt (`core:hasPrompt`) and a model (`core:usesModel`), with the tools (`core:orchestrationUsesTool`) and skills (`core:hasSkill`) it holds. The graph revision is read before the triples, so an answer is never newer than its stamp.
- An uncovered required capability is an abstention `LOAD_SET_NO_DESIGNATED_COMPONENT` naming the capability and carries no answer: a partial set is never returned. A chosen tool from a pack revision older than the newest the index holds for its connector refuses `LOAD_SET_STALE_PACK_REVISION`.
- Resolution is `Optimization`; evidence class is `Claim`. Each chosen tool has one premise `load_set:component=<id>/<capabilities>/<score>`; a component with no pack origin is an `Observation` of the graph revision instead of a pack claim.
## Usage guidance reads the pack from the graph and seals its own classes (R177.1 to R177.5)

- `UsageGuidance` and `UsageStep` live in `medulla-decision-types` (beside `LoadSetAnswer`), because `FamilyAnswer::UsageGuidance` must name them and `medulla-decision-outcome-types` depends on `medulla-decision-types`. The old path is removed; no re-export.
- The question is three params (`connector`, `job_class`, optional `graph`), not a body struct: there is nothing beyond the two IRIs to carry.
- A step whose skill shares no capability with any tool of the connector has no tool and is left out of the guidance; when every step is left out the family abstains with `USAGE_GUIDANCE_NO_STEPS`.
- `usage.min_trials` stays the registry knob of `knob_config.rs` (one declaration); the family reads the resolved value and records it as a `knob:usage.min_trials` premise.
- The record stage's rule "an answer resting on pack claims is a claim" would force `Claim` on every guidance. The family therefore seals its own resolution kind and evidence class on `AnsweredFamily`, and the record stage honours them when present.

## R177.1: the usage-guidance answer type lives in the decision types crate

The `usage_guidance` family answers with a `FamilyAnswer` variant, and `FamilyAnswer` lives in the decision types crate. The outcome types crate depends on the decision types crate, so a type the answer carries cannot live in the outcome types crate. `UsageGuidance`, its parameter names and its refusal table therefore stay in `crates/medulla-decision-program-types/src/decision/usage_guidance.rs`; the earlier copy in the outcome types crate is removed so there is one definition.
- The index records carry no provenance marker, so the record's evidence class is `Observation`: its premises are observations of the index at an epoch and definitions of the schema and knobs.

## R170.2: team coordination fallback (design calls)
The team read follows the edit concentration pattern (`stat_team.rs`): the question names a `graph`, a `team` node and carries the observed `channel_signal`; the family reads the caller's RLS-filtered snapshot. A `Team` node and `TeamMember` nodes carry marker properties, and a member names its team in `boundToTeam`; one such visible member is enough ("one explicitly bound member" means at least one). Freshness is `now_ms` from the execution context against `team.signal_max_age`, inclusive at the limit, and gates only the primary channel: an unavailable channel selects the team whatever the signal's age. A well-formed question with no legal option is an abstention with a registered code (DE-REFUSE-VS-ABSTAIN); a malformed one (wrong option set, missing param) is refused. The outcome is an advisory scoring the legal option one and the other zero, sealed with `ResolutionKind::Constraint`. The knob `team.signal_max_age` is a decision-policy knob (DECISIONS DE-R059.1-KNOBS): the fallback decision reads it to choose, so it is declared in `team_coordination.rs`, registered in `knob_families`, read from the pinned policy and sealed as the premise `knob:team.signal_max_age=<value>`. It is not a registry knob and has no `knob-table.md` row.

## R170.3: team records and their shape (design calls)
`boundToTeam` binds both a `TeamTask` and a `TeamMember` to a `Team`, so its domain is the union of the two classes and the inverse-of-`hasTask` claim is dropped (a member is not a task). The shapes companion `a2a-v1.shapes.ttl` requires exactly one IRI `boundToTeam` on a `TeamMember`; the core spec table loads it with the module. The shape is reached through the served `ShaclValidate`; the node write itself stays the existing graph write, with no new write path.

## R171.2: planning admission comparison (design calls)
`compare_features` returns only the design differences. A feature whose container is absent from the view is `MissingKind::Edge` (nothing in the view reaches it); a feature whose container exists but whose attach file is not one of its `support` paths is `MissingKind::AttachPoint`. A gap digest that no feature covers is not a feature difference; it is the `ADMISSION_GAP_UNCOVERED` refusal of R171.4. The family wiring that calls the function is R171.3.
## Skill upgrade admission through Decide (R167.3, R167.4)

- The admitted answer is an advisory score `admit_upgrade`, sealed with `ResolutionKind::Constraint` (the family's `resolution_kind` hook) and the generic `Claim` evidence class, because the caller supplies both schemas. `Decide` writes nothing.
- `SkillUpgradeReceipt` moves next to the request in `medulla-decision-types`: the record's `FamilyAnswer` lives there and carries the receipt, and the outcome crate depends on that crate, not the reverse. The type was new and narrowly imported, so no re-export is left behind (hard cutover). `compare_contracts` and `ContractDiff` stay in the outcome crate.
- A breaking upgrade without a declared migration and a claimed digest that differs from the recomputed one are well-formed requests that the evidence does not support, so each is an abstention with its registered code and no receipt (the row text names abstentions). A malformed request (wrong option, missing or invalid `skill_upgrade` param, unsupported schema version) is a request refusal `PARAMETER_INVALID` raised before any store read.
- The request gains two optional claimed digests so the digest-mismatch refusal has something to compare; absent claims are not checked.

## Feedback loop through Decide and the decision log (R169.3, R169.4)

- The round is one typed `feedback` param and the caller's bound a typed integer `bound` param. The answer is an advisory score pair `continue` / `stop`, sealed as a constraint. The stop reason is not stored beside it: a stop with zero findings is `NoFindings`, a stop with findings is `RoundBound`, so the continuation is derivable from the record alone.
- The durable continuation is the decision log's committed record, not an assembly record: `DecisionCommit` stores assembly records and the statistical log refuses advisory records, so the log's verify-replay gains a dedicated path for this kind. It re-derives the outcome with the same pure function the family concludes with (`round_outcome`) and compares it with the sealed outcome. The record carries no family answer.
- The replayed-key check reads the caller's own earlier records through `ExecutionContext.reader` (DE-LOG-READER: one way for a family to read the caller's log, with the log's tenant and principal rule). A round with identical content is an idempotent repeat; other content under the same loop id and round is `FEEDBACK_REPLAYED_KEY`. A decision run without a served caller has no reader and skips the check.
- All three refusals are typed wire refusals that record nothing, because each names a request the engine cannot evaluate (DE-REFUSE-VS-ABSTAIN). An absent checker report is the all-zero digest, since the record's digest field is not optional.
- `Harness::reopened` closes a harness and opens a fresh one over the same persisted store, for the restart case of the continuation proof.

## R167.5-R169.6: evidence premises (design calls)
`SkillUpgrade` seals `upgrade:contract_comparison previous=<hex> new=<hex> diff=<identical|additive|breaking>` and `upgrade:migration=<id|none>`; `FeedbackLoop` seals `feedback:findings digest=<hex> count=<n>`, `feedback:instruction digest=<hex>` and `feedback:round=<n>`. All are `Claim` premises with `Request` provenance, because the caller supplies the schemas and the findings; the record class is the weakest premise. The journey tests use the production `handle_decide` dispatch; the feedback journey commits through `DecisionLog` and reads the continuation from a fresh `Harness`.

## R170.4/R170.5: team refusals and evidence (design calls)
`TEAM_NO_BOUND_MEMBER` is renamed `TEAM_NO_FALLBACK_AVAILABLE` (hard cutover; R170.2's row text follows). `TEAM_SIGNAL_MISSING` (no typed channel signal) and `TEAM_MEMBER_UNBOUND` (a visible `TeamMember` node whose `boundToTeam` is absent or empty; never read as belonging to the asked team) refuse the request with their registered code; `TEAM_SIGNAL_STALE` and `TEAM_NO_FALLBACK_AVAILABLE` stay abstentions of a well-formed question. Evidence: `team:channel:<channel_id> available=<bool> observed_at_ms=<ms>` is a `Claim` (the caller observed it) and `team:members:<team_id> digest=<sha256 of the sorted bound member ids joined by newline>` an `Observation`; the per-member premises of R170.2 are replaced by the digest.

## R171.3/R171.4: planning admission wiring (design calls)
The family reads the graph named by the `graph` param (the same RLS-filtered snapshot a team question gets) and derives the view with `derive_architecture_view_of_snapshot`, which is `derive_architecture_view` over a snapshot instead of a live core; nodes whose `tenant_id` is another tenant's are skipped. The view digest is the SHA-256 of the view's canonical JSON (fixed field order, sorted containers and edges). An admitted plan seals `FamilyAnswer::PlanningAdmission` (repository, revision, view digest, no differences); a plan with differences is held (`ADMISSION_FEATURE_UNWIRED` names every unwired feature) and seals no answer, so the answer is derivable from the request. A `task_plan` question that carries a `planning_admission` plan and a `graph` param is gated by the same `require_admitted` function and refused with the admission code unless the plan is admitted.

- Adapter before rank (R172.13): the designation question resolves its adapter where it already reads the graph (`with_runtime`), not inside the index crates, because the adapter state lives in the Agent Library and the rank crate holds no I/O. Scope order is the one required capability's scope, then the graph scope, then none; the task embedding is re-normalised after the adapter so cosine stays a true cosine; an adapter of another width serves the base vector. The adapter revision named in the premise is the activation time of the pointer move.
- Designation budgets (R172.10): the group reads the resident index directly at the reference load and reports `resident_bytes` from the snapshot. The index currently keeps u8 codes, f32 vectors and a graph copy per slot, which is above the `1.25 * N * dim` budget; the nightly check reports that breach instead of hiding it.
- A record carries an optional `PackOrigin` (connector, binding revision, pack digest, entry digest). A record without it has no provenance marker, so its evidence class is `Observation`: its premises are observations of the index at an epoch and definitions of the schema and knobs. A designation that rests on a pack record carries a `target_designation:` premise of class `Claim` with `ConnectorPack` provenance, and the sealed record is then a `Claim` (pack facts are claims of the connector).
- A target-class question reads every live record of the visible shards before the cut to `k` (the target filter applies first), because a target is not an indexed posting. A record matches a target when a class it applies to or executes is the target or a subclass of it, by the shortest `rdfs:subClassOf` path (smallest class IRI on a tie); with several targets a record matches when it reaches any one.
- A target class is known when the composed schema declares it (the classification keys, including classes with no subclass edge). An unknown one refuses `DESIGNATION_UNKNOWN_TARGET_CLASS`; a known one no visible record reaches abstains `DESIGNATION_NO_DESIGNATED_COMPONENT` naming the first such class.
- A pack revision is stale when a matched record's binding revision is below the newest binding revision any visible record holds for the same connector. The index is the only source, so the check reads no extra store; the question refuses `DESIGNATION_STALE_PACK_REVISION` naming the component.

## DE-R174.10: the first generation of a logical graph bootstraps
A logical graph with no incumbent (its generation pointer has no target and the graph it resolves to declares no embedding space) has nothing to regress against, so its first generation is activated by the `Bootstrapped` edge (`G05`, `Reembedding` to `Evaluated`) without the A/B evaluation (DECISIONS GEN-BOOTSTRAP). The cycle stores a `GenerationBootstrapReceipt` (verdict `bootstrap`, model, space digest, item count) under its own key, so the stored evaluation-receipt layout is unchanged; the cycle's `receipt_digest` and the pointer event name it. A bootstrapped cycle holds no `GenerationCycleReceipt` (no comparison ran). A shadow store that holds no vector and declares no space has no width, so the dimension check accepts the model's dimension and the cycle declares the model's space on it.

## R172.11 served designation journey

The capability index feed (R172.7.2) is started by the server after the primary listener binds (`spawn_post_bind_workers`), beside boot maintenance; before this nothing started it, so a published tool or skill never reached the index in a served engine. The served test owns a restartable authenticated engine over one durable store (the restart is the second engine over the same directory) and runs the first generation cycle on the commons graph through the bootstrap edge. Agents are not a designatable kind: the feed indexes tools and skills, so the journey publishes an agent and asserts it is never designated. Ordering is asserted with the cosine and prior weights at zero so the ranking shows only the learned rewards.

## Rebase onto the current train: design calls (R172.7, R172.13, R173.5, R171.3, R172.10)

- The designation family carries its runtime (resident index handle and schema closure) in `ExecutionContext.designation`, a borrowed `Option<&DesignationRuntime>` so the context stays `Copy`, and its answer in `Executed.designation` (answer plus premises). The family's answer reaches the record through `FamilyAnswer::CapabilityDesignation`. When the generic `Executed.family` answer slot lands (DE-LOG-READER), `designation` folds into it.
- `ExecutionContext.reader` is the one way a family reads the caller's decision log (DE-LOG-READER); feedback_loop reads it there.
- R173.5: the premises hook on this train takes `(request, executed, policy_digest)`, so a family whose premise subject is request-named data (the edit-concentration dimension) seals its premises while it concludes, into `Executed.sealed_premises`; the premises hook signature is unchanged and no second hook exists.
- R171.3: a `task_plan` question may carry a plan to admit and its graph beside its one proposer parameter; the proposer is the parameter that is a plan parameter, and the family returns the plan only when the architecture view admits it.
- R172.10: the designation budget check (recall floor, filtered and upsert latency, resident-byte ceiling) lives in `cargo xtask decide-budgets` (`tools/xtask/src/decide_budgets.rs`), because `scripts/check_decide_budgets.py` no longer exists (DE-MEMORY-ONE-BRANCH).
- Wire changes in this item (`DecisionLog` capability_outcome and generation_space, `Decide` designation) need the wire-vector refresh of WIRE-REGEN (`MEDULLA_WRITE_VECTORS=1 cargo test -p medulla-capabilities --test wire_vectors`); `medulla/generated/models.py` carries no type for these DecisionLog ops.
## R174.6 and R174.7.6: the decide/retrieval_learning budgets

`decide/retrieval_learning` times a bootstrap generation cycle over 10,000 nodes through the served `DecisionLog` `Learn` path, one 256-node batch per submission, and reports the engine overhead of a batch (served time minus the embedder's time for the same texts); its `p99_ms` budget is 1 ms. The query adapter's added latency is its own group, `decide/retrieval_learning/adapter_query` (`AdapterKernel::apply` at `d = 1024`, rank 8), with a `p99_ms` budget of 0.05 ms, so each budget is checked by the one budget checker (`cargo xtask decide-budgets`) on its group's `p99_ms`. The fixture (`generation_cycle_fixture`, `submit_generation_cycle`) lives in the served-test kit `stat_test_support.rs` so the bench reaches the served handler.

## R174.7.6: Discover names the capability it is asked for

`Discover` carries an optional `capability` (an IRI). The served read resolves the capability-scope adapter first and the graph-scope adapter second, the order the designation question uses (R172.13); a query that names no capability resolves the graph scope only. `SemanticSearch` and a unified plan name none.

## Family answers and sealed premises travel in one carrier

`Executed` carries no per-family fields. A family's typed answer and the premises it seals in full ride in `Executed.family` (`FamilyExecuted`: an optional `FamilyAnswer` plus the premises). Capability designation seals `FamilyAnswer::CapabilityDesignation`; the edit-concentration family seals its counted-edit premises with no typed answer, because its answer is its outcome alone. `ExecutionContext.designation` stays as a borrowed input.
The served proof of R174.7.6 (`test_scoped_adapter_served.py`) produces its records the way production does: a cold-start policy that permits exploration for the retrieval-plan question makes `Decide` explore the one declared plan, the record commits with a named evaluator role, a second principal holding that role judges it, and `record_outcome` carries the query vector and the plan template (`record_outcome_op` takes both). The first generation is established by the served bootstrap cycle, and the nodes are written through the served change-envelope write (`write_docs` in the shared kit). The proof needs a wire-vector refresh only if `record_outcome_op`'s shape is vectored (WIRE-REGEN); the wire types are unchanged.

## The capability reward table is the layout generation after the concept lineage tables

The Agent Library owner layout has three generations after the MCP catalog: the concept id and lineage edge tables, then the learned capability reward table. The offline upgrade registry carries one step per generation, `AGENT_LIBRARY_BEFORE_CAPABILITY_REWARD` being the one whose predecessor already holds the concept tables, and every upgrade from an older generation ends at the current layout (all successor tables are created empty). LAYOUT-REGEN needed: the pre-reward digest constant and the pinned Agent Library digest are for the gate fixer to refresh with the digest-printing test.

## The load set and usage guidance hot-path proofs run through the served client

`tests/decide/test_load_set_served.py` imports three generated packs of 300 tools (`tests/decide/fixtures/pack_generator.py::make_packs`), waits for the capability feed to index them and asks the served `load_set` question; it asserts the tool cap, the skill list, the agent cap and one premise per chosen tool. `tests/decide/test_usage_guidance_served.py` imports one pack, writes the job class steps through the served SPARQL update path, records outcomes for the two swappable steps' tools through `DecisionLog` (the path-success helpers) and asserts that the tool with the higher success rate leads, with its outcome counts and the step triples cited. The nightly groups `decide/load_set` (5,000 tools in 100 packs) and `decide/usage_guidance` in `benches/decide_budgets.rs` run the served `Decide` path. The load set budget is held on `p99_ms` (50 ms), which is stricter than the p95 the row names, because the budget report carries p50, p99 and peak only. The client builder `medulla.decision_client.load_set_request` is the Python entry for the question.


## R615.5: write-back audit read

Each release attempt of an approval queue leaves one `WritebackAudit` row per queued proposal (`proposal_id`, `risk_tier`, `approver` when the proposal held an approval, `change_set_id`, `as_of_ms`, `outcome` of `released` or `refused` with its registered code). The rows are one decision artifact per (releasing principal, change set), appended by compare-and-swap, so one owner never reads or extends another's rows. A refused release writes its audit rows and still refuses with the registered `PROPOSAL_UNAPPROVED`; the queue and change set are untouched. The first release writes the released rows; a repeated release returns the same set and adds none. The read is the typed `DecisionLog` op `WritebackAudit { change_set_id }` (class read, result `DecisionLogWritebackAudit`); `Get` keeps its single-entry shape. A change set the caller holds no rows for, whether unknown or another owner's, reads as an empty list, so the read never confirms another owner's rows exist.

## R650.2.1: where descriptors come from and why reliability is never stored

A pack states a capability as a `cp:Capability` individual in its ontology (properties `cp:sideEffectClass`, `cp:cost`, `cp:latencyMs`, `cp:locality`, `cp:approvalClass`, repeated `cp:scope`, and `cp:input`/`cp:output` naming `cp:Port` individuals with `cp:portName` and `cp:dataType`). Projection reads each into one typed `CapabilityDescriptor`, validates it, and writes the descriptor's canonical triples beside the surface document in the same pack-graph commit, so the Agent Library batch of the projection stays the one write. Reliability is a function of the learned reward and is derived where a descriptor is served: `derived_reliability` takes the reward's Q32 value (the reward type sits in the decision plane, which depends on the agent types, so the agent types cannot name it). A declared `cp:reliability` is refused, so the stored node can never hold a stale value.

- R650.2.3: one closure computation. `project_closure` (agent-types) follows `rdfs:subClassOf` edges downward from the requested class over an edge index built once per question; the family's capability filter reads its members, so the filter and the served `ClosureProjection` cannot disagree. `designation.closure_max_members` is a decision-policy knob (DE-R059.1-KNOBS), refused before the index is read.
- R650.2.2: the power descriptor's digests hash length-prefixed fields so no two row lists share a byte stream; the registry digest sorts heads by component id, the ledger digest sorts rewards by entity id. `AgentLibraryStore::power_digests` is the single reader; R650.3 attaches the descriptor to the served designation.
- R650.4: the row's "empty list for a foreign tenant" is realised under R172.8: a question whose visible index is empty abstains `DESIGNATION_NO_CAPABLE_CANDIDATE` with no designations and no foreign id in the sealed record; a question naming another tenant keeps R172.7's `ACCESS_DENIED`. The publication codes are raised by `persist_descriptors` before any triple is returned, so the import writes nothing for that descriptor.

- R615.6: the served journey proof is the existing L3 `high_tier_proposal_queues_and_releases_after_approval` plus the L4 `test_queue_approve_release`, which drives `DecisionLog` `Writeback` over the wire through the new client builders (`writeback_op`, `writeback_queue`, `writeback_approve`, `writeback_release`, `writeback_proposal`). The approver is the request's verified principal, so the L4 test (one principal) asserts that principal; the two-approver case stays in the L3. The nightly group is `decide/writeback_queue` (queue plus approve through `handle_decision_log`, p99 at most 15 ms in `benches/baselines/decide.json`), because `decide/connector_write_back` is already the `Decide` family group and one report key cannot hold two measurements. The wire shape is unchanged (`Writeback` exists), so no models.py change and no wire-vector refresh is needed.

## Agent Library layout chain: concept lineage, then capability reward (R172.5.1)

The learned capability reward table (`capability_reward`) is the next step after the concept id and lineage edge tables in the one Agent Library layout chain: `AGENT_LIBRARY_BEFORE_CAPABILITY_REWARD` declares the layout that already carries the concept tables, its offline upgrade creates only the reward table, and the two earlier upgrades (MCP catalog, concept lineage) now end at the current layout with all three table groups. LAYOUT-REGEN needed: the digest pin of the layout before the reward table and the current Agent Library pin are recomputed by the digest-printing test.

## R810.2 seeded compile: which split each stage reads

Candidate demonstrations come from the train split only (`eligible_examples`). Scoring is the evaluator's job; the compile emits an `EvaluateCandidates` plan step whose inputs are the unevaluated candidates plus the validation-split example refs (sorted, bounded by `MAX_PLAN_REFS`). The test split is never named in a candidate or a plan; it is read only by the held-out gate (R810.7). A cancel flag is checked before every candidate and every example ranking, so a cancelled run stops before the next candidate.

## R811.2 held-out isolation: where the overlap check reads

`PolicyEvaluation.held_out_trajectory_ids` is `BoundedVec<OpaqueId, 4096>`, serialized only when non-empty so existing evaluation record ids are unchanged. `admit_evaluation` resolves the evaluated version (never the baseline), follows a `VersionOrigin::Trained` run to its `input_capture_ids` and compares each capture's `trajectory_id` with the held-out list; the first match refuses with `POLICY_EVALUATION_OVERLAPS_TRAINING` naming the trajectory. A base version has no run, so nothing can overlap. Wire note: WIRE-REGEN needed (models.py edited by hand; wire vectors refresh at the gate).

## R803.8 harness adoption: where the three records live

The adopted harness, contrast and lesson are decision artifacts of the tenant (rows `harness-adopted:`, `harness-contrast:`, `harness-lesson:`, edges `harness-supersession:adoption:` / `:lesson:`), written by `put_decision_artifacts` as one atomic owner write together with the idempotency row `harness-adoption-write:<task_ref>:<digest>`. Admission is `register_adoption` / `register_lesson` of the improvement library, so supersession and immutability are the vocabulary's own rules. The contrast deltas come from the committed `HarnessContrast` decision the digest names (visible to the caller only); the request carries no delta. The lesson confidence is parts per million so the op stays `Eq`. Wire note: WIRE-REGEN needed for the new op and result.

R803.8 reads and revisions: no served lesson read existed, so the L4 proof reads through a new `DecisionLog` read op `HarnessLessons` (class Read, tenant-keyed, result `HarnessLessonsFound`) over the improvement library's `retrieve_lessons`; a well-formed query nothing matches abstains with `NO_LESSONS` rather than refusing (DE-REFUSE-VS-ABSTAIN). The adoption's `Evaluated` revision row of `Definition { HarnessBundle, <agent_ref>:<task_class> }` is part of the same atomic owner write, written only when the adoption is new. Wire note: WIRE-REGEN needed for `harness_lessons` (models.py edited by hand).

## R817 revision proposal list: rows, page size and client

DE-R817-USES-R803.8-ROWS: R817 does not wait for the champion promotion chain (R805.3). The served list reads the rows the engine's own writers produce: the champion move in `stat_pointer.rs` (which also retires the subject's previous champion) and the harness adoption of R803.8, which writes an `Evaluated` revision row in its owner write. The L4 test therefore produces rows through the served adoption op, with two adoptions by one tenant and a second tenant that must see none. No caller writes a row. The page size is the registry knob `revision_proposals.page_limit` (default 100, range [1, 1000]); a request limit is held to it and the old default constant is deleted. A foreign tenant's cursor resumes inside the foreign tenant's own rows, so it never confirms another tenant's rows exist (NO-EXISTENCE-LEAK). Wire note: WIRE-REGEN needed for `RevisionProposalList` (models.py, storage.py, _ids.py and the `__init__` sender map edited by hand; the wire vector file is refreshed by the gate).
## Census findings on types that are not lifecycles (R830.8 to R830.11)

The `state-machine-shape` census flags a field by its name. Four of its findings name values that never move: `SourceReliabilityWire.state` is the tag of a read answer, `StageBeacon.stage`, `StageInput.stage` and `StageAllocation.stage` are stage identifiers, and `TrainingRun.status` is the outcome of a finished job recorded once. Following the decisions SM-CENSUS-WRITERS and CONTRACT-R062.5, none of them gets a machine. Each Rust type or field is named for what it is (`SourceReliabilityKind`, `stage_id`, `TrainingRunOutcome` with field `outcome`), and the serde key stays as it was, so the stored and served forms and the generated models do not change and no layout upgrade step is needed. The row's named test asserts both the unchanged key and that production code never assigns the field after construction.
## R135.15 hot-path proof: insight write then selection served
- The L4 test `tests/decide/test_insight_selection_served.py` writes through the served `DecisionLog` `run_record` op and reads through the served `Decide`, over one published feature schema. Before any write the selection abstains, which proves it reads the stored rows and invents nothing. The `MISSING_SOURCE_RUN` refusal is asserted as the typed engine error and the selection is asserted unchanged after it.
- The served Python engine admits only its deployment tenant, so the other-tenant read stays in the Rust L3 test `insight_tests.rs::served_selection_returns_insights_with_source_runs`, which already holds the tenant-B case.
- The nightly group `decide/insight_selection` (R178.1) has its own bench fixture because the generic family loop has no stored insights: `bench_insight_selection` in `benches/decide_budgets.rs` submits 200 insights through the served `DecisionLog` and times the served selection. It uses the default group budget.
## Pure-kernel families (R751.751 to R753.755)

- **One declared subject.** `Decide` needs a candidate source, so each kernel family declares exactly one option naming its subject (the trajectory id, the window pair, the trace, the candidate), with no facts; a join declares the sorted trajectory ids. The record's candidate digest then covers what was asked, and a request that names anything else is refused `PARAMETER_INVALID`.
- **One answer carrier.** The thought-search carrier `Executed.thought` becomes `Executed.family`, a `FamilyExecuted{answer: FamilyAnswer, premises, evidence}`. Every family that answers beyond the shared outcome adds a `FamilyAnswer` variant and returns it through `Executed::from_family`; there is no per-family `Option` field.
- **Evidence computed from the request.** A join's evidence is the weakest of its sources, which the registry hook (outcome only) cannot see, so the family passes it in `FamilyExecuted.evidence`; the other families use the hook's fixed `Claim`.
- **A distilled trajectory is named by its derivation.** `trajectory_id` is `distilled:<derivation_digest>`, so the same sources always produce the same id.
- **Ratio knobs are millionths.** The `DecimalMicros` knob values become `Q32` with `micros_to_q32` (round half up); every kernel then runs on integers.


## Served kernel budget groups (R751.753, R752.753)

The generic bench fixture is not a kernel family's body, so the reward-decomposition and population-drift groups are built by `bench_served_kernels` in `benches/decide_budgets.rs`: `decide/reward_decomposition` serves a 1024-step trajectory and `decide/population_drift` serves two 2048-sample windows through the verified dispatch boundary, asserting the call is answered. The `_kernel` groups time `decompose` over 10000 steps (the 4096-step maximum, repeated) and `wasserstein1` over two 2048-sample windows. The row budgets are pinned on the kernel groups; the served groups keep the default budgets, because they include admission and the sealed record. Both families are dropped from the generic `FAMILIES` sweep so each group name is produced once.

## Curriculum promotion and autonomy verdict (R751.754, R752.755)

- Both families read the verified caller's own decision log through `conclude_with_log` and `recent_evaluations` (R159.3), so another tenant's outcomes, self-reported outcomes and synthetic records never count. The action class or stage is the question's one declared option.
- The curriculum window length is `knob curriculum.window_runs`, resolved from the policy in force; a window that is not full is refused with `CURRICULUM_WINDOW_INCOMPLETE` (R751.752), never read as a hold. The rate comparison is exact integer arithmetic on `Q32`.
- The autonomy ledger is the run of independent successes since the newest failure, counted up to `knob autonomy.clean_outcomes`. The rule that an irreversible class, and a question of safety class `Security`, `Policy`, `WriteBack` or `Irreversible`, always requires confirmation is `autonomy.irreversible_needs_confirmation`, a `Fixed` knob; the answer carries the registered code `ACTION_NEEDS_APPROVAL`.
- The rate and clean-run premises are `Observation` premises that cite the evaluated option id; the stage, class, threshold and verdict premises cite the request field.
## R654.1 and R651.1: where the rollout subject and the media attachment live (2026-11-12)
`RolloutSet` is in `medulla-decision-types`, below `medulla-decision-outcome-types` where `RevisionSubject` lives, so it cannot name that enum. A skill revision is always a program revision, so the set carries `program_ref` and the promotion layer builds `RevisionSubject::Program { program_ref }` at the point of use. The spec-proposal lifecycle vocabulary (`SPEC_PROPOSAL_*`) sits beside it and `spec_proposal_statechart_def` in `medulla-store` builds the chart, as `loop_statechart_def` does for loops. `MediaAttachment` is defined in `crates/medulla-work-types/src/memory.rs` with `MemoryRecord`, the one place both rows name.
## R705.3: how `research_next` spends a budget (2026-11-13)
- The caller declares the frontier, so the family walks the declared sources as seeds; a source's own citation links are the caller's concern and are not part of the request. The kernel still orders by expected value and applies `research.node_budget`, `research.depth_limit` and `research.value_floor_micro` from the registry.
- The spend budget is a request parameter in micro-units, not a knob: it is the caller's budget for this run, while the knobs bound the engine. Spent units are ordinary declared options whose first classification is `spent`, so the request stays one declared list and the sealed record cites them as a claim premise.
- The answer is a `FamilyAnswer::Research` with the reads, the stop reason and the remaining units. The advisory scores each read by its expected value and adds the option `stop` at `1 << 32`; the id `stop` is reserved and a declared source may not use it. Every input is a caller claim, so the record is a `Claim` resolved as `Statistical`.
## R705.4 and R705.5: per-subtask budgets, abstentions and the ledger (2026-11-13)
- A subtask's budget is declared like the other caller inputs, as an option whose first classification is `subtask` (text `subtask`, number `budget`), so the request stays one declared list. A spent option must name the subtask that consumed it. A subtask with no declared budget is bounded only by the run's `budget_limit`.
- Both refusals are abstentions through `AbstainReason::Family` with the registered codes (the row text says so; DE-REFUSE-VS-ABSTAIN follows it). `RESEARCH_NO_BUDGET` fires when a declared subtask has spent its whole budget before the walk; a read that no longer fits its subtask's remainder ends the walk as `ResearchStop::Budget`, as the global budget does. `RESEARCH_DEPTH_EXCEEDED` compares each node's declared depth with the registry knob `research.depth_limit`.
- The ledger is the sealed record's premises: `spent:<subtask>=<units>` per spent group and `remaining:<subtask>=<units>` per declared subtask after the reads, all `Claim`. DecisionLog persistence of the record makes the chain of records the ledger; nothing else is written.
## R704.2: how playbook triage correlates events and matches a playbook (2026-11-13)
- The window and the flap minimum are registry knobs (`playbook.window`, `playbook.flap_min_events`) because they bound engine memory per request, not a decision threshold. The kernel takes them as `CorrelatorLimits`, so the pure crate reads no registry.
- Entailment reuses the derivation walk: `coverage_chain` is now a thin caller of `classification_chain`, which takes any subject id and its class terms. An inbound event is a subject exactly as a component is, so there is one chain shape and one verifier for both.
- Events of one service must arrive in time order; an older event is a typed refusal, never silently reordered, because eviction relies on the queue front being the oldest.
## R706.2: how entity-resolution candidates stay in one tenant (2026-11-13)
- The index holds one vector per slot and the slot table names its `(tenant, node)`; the tenant predicate handed to `search_filtered` is a slot-owner test, so the traversal never admits another tenant's node, rather than filtering the results afterwards. `embedding_is_current` keys on tenant as well as node, so two tenants' same-named nodes never share a stored embedding.
- The kernel takes `er.candidate_k`, `er.drift_window` and `er.drift_max_ppm` as arguments; the family (R706.3) reads them from the registry. `medulla-decision-stats` gains a dependency on `medulla-ann`, which itself depends only on the numeric kernels.
- Two full windows of reviews are needed before drift is judged; fewer is `Insufficient`, never `Stable`, so a young reviewer pool never reads as healthy.
## R706.3: how the entity-resolution family gets its candidates and its reviews (2026-11-13)
- The candidate stage is a prelude beside `paper_admission`'s: the family's `refine` has no state, so the graph read and the log read happen in `serve`, and the result is recorded in the request's own params. The corpus is the embedded nodes of the graph named by `er.graph` (the semantic store of the active embedding generation); no second index is stored, one is built per request over at most `er.index_max_nodes` nodes and refused with `ER_INDEX_TOO_LARGE` beyond that.
- Ownership never comes from a caller-writable node property. The corpus is the nodes the graph ACL and the engine's one row-visibility check (`GraphVectors`, the same view the other decision reads use) let the caller see; each is stamped with the request's verified tenant in the slot table, and the slot-owner predicate sits inside the ANN search. A node of another owner that forges `tenant_id` equal to the caller's is not visible, so it is never indexed (the L3 test seeds one).
- A neighbour pair is weighed at the anchor option's declared numbers times the cosine of the neighbour to the anchor's side (floored at zero). It therefore never outranks the pair it grew from, and the conformal set still decides whether anything acts; a near-duplicate neighbour dilutes the anchor and the family abstains, which is the guarantee working.
- Reviews are recognised by the option id of the reviewed decision, `er:<tier>:<left>|<right>`, built by `proposal_option_id`; the tier is read back by `tier_of_option`. Counts and drift use the one label rule (independent, observed, at the fidelity floor), so they equal what `DecisionLog` `Aggregate` reports per option.
- The accept-rate drift is computed over every tier's reviews in arrival order. The result is a premise and the `head_drift` gauge; holding probabilistic proposals back is R706.4.
- The `er.review.*` params are engine state: a request that supplies one is refused with `PARAMETER_INVALID`.
## R706.4/R706.5: how the entity-resolution family refuses, abstains and records proposals (2026-11-13)
- The graph holds no per-node tenant a caller cannot write, so `ER_CROSS_TENANT` is decided by the same row-visibility check as the corpus: a pair with one side held by the asking tenant and one side not is refused, in the candidate stage, with one message whatever the reason (another tenant's node or an absent one). A pair with neither side embedded carries no embedding evidence and is not refused.
- `ER_BELOW_THRESHOLD` and `ER_DRIFT_HOLD` are abstentions (DE-REFUSE-VS-ABSTAIN) sealed as `AbstainReason::Family`. Below threshold is the ladder's advisory outcome (top probability under the certified act threshold) whose leading option is a proposal; a declared exact pair keeps `InsufficientConfidence`. Drift hold is checked first and applies to a leading `probabilistic` proposal while `er.review.drift` is `drifted`.
- Model and hash are engine-derived and ride on the proposal option's texts, because `premises` sees only the request and the params are bounded; the caller cannot supply them. The proposal hash is SHA-256 of the two node-text hashes (`TenantScopedEmbedding.content_hash` is per node, a proposal has two).
- An acted probabilistic result adds the `Claim` premise `er:hypothesis:<proposal_id>`.

## R707.3: how `feature_match` and `FeatureLedger` carry their data (2026-11-13)
- Features are declared options, so the question stays one declared list: the label is `classification[0]`, the project and name are texts, and an embedding cosine for a pair is a number keyed `cos:<peer>` (the embedding itself is computed outside the question; the family takes the cosine as an input, as R707.2 specifies). A cosine declared from both sides must agree, or the question is refused.
- A gap is a feature of another project with no match to a local feature. The question's gaps are closed by one `PlanProposal`; its id is a digest of the sorted gap ids and its rationale digest covers the matches, so the same question names the same plan.
- The ledger is one statechart instance per tenant holding the entry map, written by the `FeatureLedger` handler only, like the claim and belief stores. The instance chart has one state; the lifecycle is each entry's `LedgerStatus`, moved only by `LedgerStatus::apply` through `advance_ledger`, so there is one machine and one writer. `Plan` checks its single `expected_revision` against every entry it names and writes them in one store write.
- Refusals use registered codes: `PARAMETER_INVALID`, `REVISION_CONFLICT` and `TRANSITION_REFUSED`. R707.4 later adds the ledger-specific codes (`LEDGER_REVISION_CONFLICT`, `LEDGER_CLOSE_NO_CHANGE`) and replaces `REVISION_CONFLICT` for a stale revision.
- The Python client sends through the generic sender (`DecisionClient.feature_ledger`), like `semantic_enrich`; the wire vectors and `models.py` follow the WIRE-REGEN refresh.
## R707.4: how the ledger asks whether a change is known, and what makes a name-only match (2026-11-13)
- `IngestApi` had no method and no implementer. It gains `change_known(lookup, closed_by)`, implemented once by `IngestSeam` in the repository index handler crate, which owns the commit node id scheme (`commit:<digest>`, type `Changeset`). The caller supplies a lookup that answers only for rows it may see, so the handler stays below the graph registry and an absent change and a hidden one read alike.
- The `Close` handler resolves the change over every graph the caller may read before it opens the ledger, and `close` refuses `LEDGER_CLOSE_NO_CHANGE` after the entry is found and before the compare-and-set. The generic `REVISION_CONFLICT` is replaced by `LEDGER_REVISION_CONFLICT` for both a stale revision and a store version conflict. The three codes join the `feature_match` module `REFUSALS` table, which is also the ledger's.
- A pair is name-only when its canonical names are equal, the name reaches `match.entropy_mbit`, and no cosine links the two. Token similarity of such a name is already zero, so the old behaviour silently scored it; the question now refuses with the typed code (`name_only_pair`), checked before `dedup`.
- The served Python ledger test indexes a repository commit first so its close names a known change.

## R753.755: where the probe verdict type lives (2026-11-13)
- `ProbeVerdict` is defined once, in `medulla-decision-types` (`trajectory_verdict`), below the outcome types, because the admission answer names it and the outcome crate depends on the decision-types crate. `red_team` and the `probe_verdict` family import it from there; the outcome crate no longer defines a copy and nothing re-exports it. The red-team attack, transform and scorer records stay the agent-component types.
- A family carries its answer in the one `Executed.family` field (`FamilyExecuted { answer, premises, evidence }`, the `spec/fde-executed-family` shape). `evidence` is the class a family computes from its request (the trajectory join takes its weakest entry, research and feature matching are claims); `None` leaves the registry hook and the generic rule. `Executed::from_family` builds the executed result of a family that answers without the matrix ladder.

## One family field on Executed (rebase onto the train)
`Executed.family` is the only field a family uses to carry its typed answer. It also carries the resolution kind and evidence class a family seals (the fields the train's earlier `answered` carried); the `answered` field and its type are removed and every family writes `family`.
## R154.2: how the scaling limit is enforced
The `decide/memory_scaling` bench loads N, 2N and 4N facts through `MemoryRemember`, measures `MemoryRecall` p95 at each size and writes `scaling` samples to the budget report. `cargo xtask decide-budgets` computes the growth per doubling, `(p95_large / p95_small)^(1 / log2(size ratio))`, and fails above `scaling_limits.<group>.max_growth_per_doubling` (2.2).

## R703.3: how skill evolution reads skills, vectors and terms
The `SkillEvolution` family is advisory and writes nothing. Its candidates are the tenant's visible skills read through the same tenant-bound library scan every library question uses (`kinds` must be exactly `[Skill]`), so another tenant's skill is neither a candidate nor a visible id: a requested id only that tenant holds is a gap. Run-trace facts arrive as two IRI lists, one entry per request or use, so the counts (`requested_by_runs`, `uses`) are tallies of the lists. A term is a neologism when the one capability IRI resolver (`agent_ontology::native_under` against `eg:capability`, moved from the pack annotation check so there is a single resolver) rejects it, which is the `AbstainReason::UnresolvedCapabilityIri` condition, and its use count reaches `skill.neologism_min_uses`; the family keeps that reason as a premise (`unresolved_capability_iri:<term>:<uses>`) and does not abstain, because other proposals in the same answer stay valid. Library entries carry no vectors, so the engine reads each visible skill's stored vector from the graph named by `skill_embedding_graph` through the caller's graph access (graph ACL and row-level check) before the family concludes, quantises it to integers and records it in `skill_embeddings`; the request can never supply that parameter. A skill without a stored vector has cosine zero and never merges. The blocking key is `AgentComponentEntry::side_effect_class`, derived from the entry because no descriptor store exists for skills: a tool's declared side effects map to the class, a destructive hint is `Irreversible`, any other side-effecting component is `External`, the rest `ReadOnly`. Merge options score in Q32 by the Jaccard overlap; gaps and neologisms score full. The new `QuestionKind::SkillEvolution` variant needs a wire-vector refresh (WIRE-REGEN) and a `decide/skill_evolution` bench group, which `benches/decide_budgets.rs` registers.

## R703.4 and R703.5: named pairs and the evidence a candidate cites
A named pair (`pair_a`, `pair_b`) is judged against the same tenant-bound library scan as every other candidate. A skill outside that scan and a skill nobody published refuse with the same `MERGE_PAIR_NOT_VISIBLE` text, and visibility is judged before side-effect classes so a class mismatch never confirms that a foreign skill exists. The two codes are family refusals reached as `PARAMETER_INVALID: <code>: ...` like the other families. Naming a valid pair narrows the merge proposals to that pair; gaps and neologisms are unaffected. The run-trace ids a candidate rests on come from the caller in the typed JSON param `candidate_traces`, because the engine holds no trace-to-skill index; each candidate cites at most `MAX_MERGE_EVIDENCE` distinct ids in its `candidate:<option_id>` claim premise. The library rows a merge cites are `Definition` premises with `Publisher { component_id, definition_digest }`, one per row however many merges cite it. The answer is advisory, so the generic class cap seals it at `Claim`.

## R704.3: how playbook triage reads events and playbooks
The question's candidates are the caller's own events, one declared option each (`option_id` the event id, `classification` `[service, kind, ticket classes...]`, number `at_ms` the time in whole milliseconds as a plain integer, because a millisecond clock shifted into Q32 overflows). Events are sorted by time and fed to the `Correlator` with the registry knobs `playbook.window` and `playbook.flap_min_events`, so a request is correlated on its own events only. The playbooks are the tenant's `Playbook` library components, read through the tenant-bound library scan; their steps travel as the `steps` attribute (a JSON array, validated at publish so a malformed playbook is refused then, not at query time) and their evidence class as an optional `evidence_class` attribute, defaulting to `claim`. A playbook proposes once, for the first trigger that selects it; options are `step:<playbook_id>:<step_id>` in playbook-id then step order, scored `1 << 32`. A step that writes is named in a claim premise with the governed route (`connector_write_back`, R043) and is never run. The playbook-triage bench fixture needs published playbooks and an event burst, so the kind is not in the generic bench family list.

## R704.4 and R704.5: refusal, abstention and the evidence of a playbook proposal
A request is refused when it asks the engine to carry a playbook out: `execute` set to true refuses `PLAYBOOK_EVALUATE_ONLY` from the family constraints, before any library read, and a non-boolean `execute` is a plain invalid parameter. A well-formed burst that no playbook answers is valid input the evidence cannot answer, so it abstains (DE-REFUSE-VS-ABSTAIN) with `PLAYBOOK_NO_TRIGGER` through `AbstainReason::Family`; its detail names the trigger kinds the burst raised that the tenant has no playbook for, or says the events raise none. A step that writes keeps its governed-route premise and now states `reason=EvaluateOnly` in the same fact, so a reader sees that the engine names the step and never runs it. Every proposal seals a `Definition` premise per proposing playbook (publisher component id and definition digest, revision in the fact) and a `Claim` premise per correlated event: the whole in-window burst of a flapping service, or the one event of any other trigger. An event that raised nothing is not cited. The record's class is the weakest of these, the claim. Both codes sit in the `PlaybookTriage` row of the family refusal table.

## R703.6: the skill-evolution journey and its bench group
The L3 journey publishes skills in two tenants, submits requested skills and terms and an embedding graph, and asserts the three proposal kinds (gap, neologism, merge), the advisory outcome sealed as `Statistical` at class `Claim`, a typed refusal for a named pair of different side-effect classes, the other tenant's skill appearing in no candidate of this tenant, and the library's published definitions (ids and digests, both tenants) identical before and after. The nightly group `decide/skill_evolution` has its own served fixture (a 256-skill library block, requested skills and used terms) and is removed from the generic family list, because the generic request carries no body and would time a refusal; the fixture asserts the answer names a gap and a neologism. Its budget is the default group budget of `benches/baselines/decide.json`.
## R753.753: the trajectory bench groups time answers, not refusals

The generic family loop in `benches/decide_budgets.rs` drives every kind with the
route fixture, so a kernel family answers it with a refusal. `decide/trajectory_join`
(a valid 64-trajectory join) and `decide/step_verification` (a valid 256-step trace)
therefore have their own served fixtures and are left out of the generic loop;
`decide/trajectory_join_kernel` times `join` over 256 trajectories. The three share
the row's budget in `benches/baselines/decide.json` (p50 2 ms, p99 6 ms, peak 4 MiB).
The group bodies build a request through `kernel_asked`, which re-kinds the served
fixture's request with one typed body parameter.

## R801.7: one usage read through `Method::Usage`

The read is one more op of `UsageOp`, not a second method: the per-op policy (`is_mutation`
false, scope `usage:read`) already routes a read and a write of the same method differently.
The rollup's `DayRollup` moved to `medulla-types` so the result type and the store share one
definition. The cursor is the last returned record key, hex-encoded with the `hex` crate the
handler already depends on, and the store refuses a key outside the caller's tenant record
family with `USAGE_BAD_CURSOR`, so a cursor never reaches another tenant's rows. A model filter
is normalized like the ledger's own keys before it is compared.


## R803.7 contrast measured from stored evidence

- The contrast request carries trace ids only. The engine measures each delta from stored evidence: the `RunTraceRecord` committed through `DecisionLog` `RunRecord::Trace` (read through `ExecutionContext.reader`, visible only to the committing principal in the caller's tenant), the independent `:Score` rows with a `scoresRun` edge to the run's node, and the usage-ledger cost of the run (`AgentLibraryStore::run_cost_micro`).
- DE-SCORES-RUN-IS-AN-EDGE: `scoresRun` is an object property, so it is read as an edge from the `:Score` node to the run node (whose node id is the run id), never as a literal on the score node. The request carries no tenant; the verified context supplies it, and another tenant's runs are read as unknown ids.
- A retry is a step repeating the kind and action of an earlier step that ended in an error. `tool_selection_delta` counts `ok` tool-call steps. Deltas are on the Q32 scale (counts shifted by 32, scores from millionths).
- An absent trace, score row or price leaves the candidate unprobed, so the kernel abstains `insufficient_evidence`; no number is invented. A stored probe run with another conditions digest refuses `HARNESS_CONTRAST_TRACE_MISMATCH`.
- The reader field on `ExecutionContext` matches the one of the step-verification branch; the two fold into one field when the train lands both.
## R180.4: how process decisions read tables and plans
- Tables are read from the caller's RLS-filtered graph view (nodes of the DMN graph mapping), never from a caller-supplied copy. The mapping stores clauses without a position and no output value list: clause order is the natural order of the element ids, and PRIORITY / OUTPUT ORDER tables refuse with `DMN_EXPRESSION_UNSUPPORTED` until the mapping carries a clause index and output values (a follow-up row on MEDULLA-CQ-ORCH-R702.5).
- A branch step is resolved inside the family from the sealed plan in the caller's own decision log, read through the `LogReader` the family's `conclude_with_log` hook receives (the same reader `path_preference` uses; DE-LOG-READER folds that hook into `ExecutionContext.reader` when the reader branch lands); there is no engine-written request param and no second log read.
- The verdict is carried as the record's `FamilyAnswer` in `Executed.family` (`FamilyExecuted`, DE-EXECUTED-FAMILY-SHAPE), never a new field on `Executed`.
- Premises: one `dmn:rule=<id>;table=<iri>;hit_policy=<p>` Observation per matched rule, `input:<name>=<value>` claims per input, and a `branch:task=<id>;taken=<ids>;default=<bool>` Observation for a branch.

## R180.5: refusal versus abstention (DE-REFUSE-VS-ABSTAIN)
- A well-formed question the stored rules cannot answer abstains with a sealed record under its registered family code: `DMN_NO_RULE_MATCHED` (UNIQUE, ANY or FIRST matched nothing) and `BRANCH_NO_ARM` (no arm held, no default arm, branch declared exhaustive). Both stay in the kind's code table and are not `StatisticalErrorCode` variants.
- Input the engine cannot evaluate refuses with a typed wire error and writes nothing: `DMN_TABLE_UNKNOWN`, `DMN_INPUT_MISSING` (names the input), `DMN_UNIQUE_VIOLATED` and `DMN_ANY_CONFLICT` (name the matching rule ids), `DMN_EXPRESSION_UNSUPPORTED` (names the entry), `PLAN_UNKNOWN` (also for a plan the caller cannot see) and `BRANCH_CONDITION_UNDECIDABLE`. A decision table an arm cites that matches nothing is the arm's failure, so the branch refuses `BRANCH_CONDITION_UNDECIDABLE` rather than abstaining under a table code.

## R180.6: evidence class
- The family states `Observation` for an answered verdict (the table and sealed plan are stored content). The resolution is `Constraint`, so the generic advisory cap at `Claim` (DE-ADVISORY-CLASS-CAP) does not apply.

## R180.7: process decision hot-path proof
- The Python test imports the DMN fixture through the served `ProcessDocumentImport` (MEDULLA-CQ-ORCH-R702.9), so the table the family reads is the one the document mapping writes, not a seeded node.
- The bench group `decide/process_decision` seeds the same node shape the mapping writes (a 100-rule UNIQUE table) and times the served `Decide`; its budget (p99 at most 2 ms) is in `benches/baselines/decide.json` `group_budgets`.
## Instruction-disclosure events share the R137.100 family (R143.3-R143.5)

Decision (DECISIONS DE-ONE-INSTRUCTION-DISCLOSURE): the event mode extends `InstructionDisclosureFamily`; a request with `trigger` and no `phase` is event mode. The typed event is the record's `FamilyAnswer::DisclosureEvent` answer, carried through a new `Executed.disclosure_event`; no stored field is added, so no layout change and no digest change for existing records. The prior event is read through `ExecutionContext.reader` (DE-LOG-READER; the field is added here as `Option<&LogReader>` and set by `decide_blocking`) by `stat_log::latest_disclosure`, which walks at most `disclosure.scan_limit` (default 256, [16, 4096]) newest visible `InstructionDisclosure` records. An evaluate-only record cannot use the statistical replay, so `DecisionLog` Commit verifies a disclosure-event record with `stat_replay::verify_disclosure_event`: digest, kind, event validity, the sealed premise, and the event being exactly the next one of the caller's log (the commit is the compare-and-set); an identical re-commit is idempotent. Refusal codes are all registered `StatisticalErrorCode`s and in the family `REFUSALS` table; `DISCLOSURE_NOT_CHANGED` and `DISCLOSURE_INITIAL_REPEATED` reuse `DISCLOSURE_HASH_UNCHANGED` and `DISCLOSURE_PRIOR_UNEXPECTED`. `DISCLOSURE_SET_UNDEFINED` abstains with `AbstainReason::Family`. Event records seal `ResolutionKind::Constraint` and `Claim` evidence (one Claim premise per event).

## R143.3: the event rides FamilyAnswer through the one family answer slot
The instruction-disclosure event is carried as `FamilyAnswer::DisclosureEvent` in the executed family answer (`Executed.answered`, resolution `Constraint`) and sealed in the record's `answer`; no per-family field is added to `Executed` (DE-EXECUTED-FAMILY-SHAPE). The decision log reader is the one `ExecutionContext.reader` (DE-LOG-READER).

## R135.16 and R135.17: reuse the procedure, not the answer (2026-11-19)

Two outside designs were assessed against the engine. The notes below describe their features only.

**Assessed: a cache layer in front of an agent.** It has three parts. An intent router compares a request's embedding with stored example phrasings. Above a threshold it returns a structured target, and it calls no generative model. Versioned playbooks hold the steps that answered a request type. Session and long-term memory hold context. Measured behavior: a reused final answer goes stale, for example a refund that still reads "processing". A reused procedure, run again on live data, stays correct. It is about twice as fast, because it skips the planning model call.

What the engine already owns. Compiled programs keyed by task signature are R135.1 to R135.6. A program is the versioned procedure: literals become parameters, and its digest names its version. Promotion on a pre-plan test receipt is R135.7. Task plans over the skill library are R134. Session and long-term memory are R651. The answer cache is MEDULLA-DURABLE-KERNEL-R800. It admits an answer by worth. It serves the answer only while every dependency generation is current (MEDULLA-FEDERATED-QUERY-R017). It also needs the volatility window and the foreign watermarks to be current (MEDULLA-FEDERATED-QUERY-R018, R800.2 to R800.4). A stale answer is a miss, never a hit. The engine stores no final agent answer for reuse. So freshness-bound answer reuse needs no new row, and a volatile request reuses a program, not an answer.

Gaps found. `ProgramLookup` matched the exact task signature only, so a paraphrased request missed. It also returned no bound arguments, so a caller could not run a program without planning. Nothing recorded whether a reused program worked.

Adopted:

- R135.16: example phrasings and the task signature are embedded at commit through the bounded provider of MEDULLA-FEDERATED-QUERY-R040.5.4. They are stored in the semantic index of the program's graph. A lookup by request text returns the nearest program at or above its threshold, with every parameter bound, or abstains. Binding uses declared phrasing templates. It never replays a source literal that a phrasing marks as a slot. No generative model runs on this path.
- R135.17: the caller reports each reuse as a hit, a fallback or an abstention. A program whose recent replays fall back at or above a rate stops being served.
- MERISTEM-HARNESS-CYCLE-R022.4 to R022.8 (consumer): the run loop asks for a program before its planning call. On a match it runs the bound steps on live tools and skips planning. It falls back to full planning on an abstention or a failed step.

**Assessed and rejected: knowledge-graph triples injected into a fine-tuned model's attention.** The method injects graph triples into the attention layers of a fine-tuned language model. Reasons for rejection:

- It needs custom model weights. The engine holds no generative weights (R015).
- Reported top-1 accuracy is 16 to 40 percent. That is below a threshold-gated exact or semantic match with abstention.
- An answer carries no provenance. Every engine answer names its premises and evidence class (R002).
- It has no update or invalidation path. A changed fact needs retraining, whereas R017 and R018 invalidate by dependency.
- It answers single-hop questions only.
- Its one reusable idea is hierarchical cluster pruning of the candidate set. MEDULLA-CLUSTER-R008.1 (coarse quantizer over clustered partitions) and the low-storage approximate index of MEDULLA-FEDERATED-QUERY-R040.5 already specify it.

No row is added for the rejected method.
- DE-R821-ADOPT-THEN-CHAMPION: a retrieval strategy is adopted through the `Promotion` question and its champion pointer only. `AdoptRetrievalStrategy`, `AdoptionRequest`, `RetrievalAdopted` and the receipt-only gate are removed. The sealed paired ranking receipt is read as `HeldOutEvidence` of kind `RankingEval` (`stat_promotion::ranking`), judged by `subject_gate` with `retrieval.adopt_margin` as the margin and no case floor beyond one query. The question carries `challenger_ref` and `baseline_ref` because a ranking receipt scores several algorithms; an active champion fixes the baseline, so a stale `baseline_ref` refuses `ADOPTION_NOT_PROVEN`. A held challenger leaves no promote record, so the pointer cannot move. A champion lives in one place with one rollback. WIRE-REGEN: models.py drops the adoption write and result.
- Open: routing adoption through the `Promotion` question (a ranking receipt mapped to held-out evidence, then `qualified_champion`) is the continuation `de-r821-promotion-route`.
## Rerank calibration head (R822)
- **Pairs come from judged outcomes, not local fusion scores.** A returned unit of an independently judged successful run is a pair of its recorded raw score and whether the answer cited it. A run that recorded no scorer version or no score contributes nothing, so a fit never invents a score.
- **Pooling to the knot limit keeps the curve monotone.** Pool-adjacent-violators runs over the distinct scores. If more than 64 blocks remain, the two adjacent blocks with the closest rates pool; pooling neighbours never breaks the order, so the curve stays monotone and the receipt `passed` flag is a real check.
- **The champion is a revision subject, not a bespoke pointer.** The curve's pointer key comes from `RevisionSubject::RerankCalibration`, and activation reads the curve's own passing receipt, as every other subject does.
## Index-side adapters (R174.7.3.2)
Decision: the transform `W = I + sum(g_i u_i u_i^T)` is symmetric, so `q . (W d) = (W q) . d`: an index-side adapter is the same fit as the query-side one, evaluated by the same held-out comparison, and its receipt records `side = index`. The side is a field of the adapter body (left out of the canonical bytes when it is `query`, so existing digests hold), because the stored adapter is keyed by body digest and two sides of equal directions would otherwise overwrite one receipt. An index adapter is materialized, never pointer-activated: the generation cycle applies it to the active generation's stored vectors, the existing generation receipt qualifies the shadow, and the generation pointer move is the activation. The cycle then queries the shadow with the base query. A node the active generation does not embed (or the caller cannot see) is left unembedded, which the receipt's embedded-count rule rejects if it leaves the shadow smaller than the active generation. Background capacity for such a cycle is CPU, not an embedding endpoint.

## Correction batch: kernel output and who builds the MutationBatch (R702.2)
`commit_correction` returns a `CorrectionBatch` of node and edge writes, not a `MutationBatch`. A `MutationBatch` needs the verified envelope, scope identity and placement epoch of the request, which only the handler holds; the kernel crate stays free of the protocol crate. The handler lowers the batch to the operations of exactly one `MutationBatch` and commits it through the change-envelope authority, so the correction node and its three effects are all present or all absent. The receipt id is the SHA-256 of the canonical correction, so a replay writes the same node ids.

## Failure ingest and correction record: one planned batch, committed by the router (R701.3, R702.3)
Decision: the decision plane holds no graph gateway, so `handle_failure_ingest` and `handle_correction_record` return a `PlannedWrite` (one `BatchUpdate` operation list plus the typed reply) and the router commits the list through `dispatch_graph_op` under the request's verified context before it answers (DE-R174.9.8: graph facts go through the durable mutation path). A refused commit answers the refusal and never the reply. Rows are stamped with the verified tenant and owner and are private to the writer. The gap node id derives from the SHA-256 of the signature and the correction node id from its receipt id, so a repeat call finds its nodes and plans nothing; an addressed gap is never reopened. `Record` embeds the correction target with the engine's configured embedder and stores the vector with the correction node in the same planned batch (an `add_embedding` operation), so the vector index holds exactly the corrections that were written. `Nearest` embeds the asked target the same way, searches the index with `Method::SemanticSearch` through the dispatch seam under the caller's verified context, keeps the caller's visible correction nodes and feeds `nearest_corrections`; there is no token-overlap path and no follow-on row. The L3 tests drive the served dispatch (router, planned batch, `dispatch_graph_op`) in the served-tests crate, which can reach the router; the Python L4 tests call the client methods. Wire vectors need a refresh (WIRE-REGEN); the capability snapshot for the two new methods needs the gate fixer's regeneration.

## Failure refusals and gap evidence (R701.4, R701.5)
Decision: the gap's membership has one record, the `DERIVED_FROM` edges written in the same batch as the gap node; `Get` reads members from them and the node no longer carries a `members` copy. The refusal codes are `TOPIC_NOT_FOUND` (an unknown gap or another tenant's gap, per NO-EXISTENCE-LEAK), `TOPIC_SOURCE_UNLINKED` and `FAILURE_NO_RUN_TRACE`; a pattern below `failure.min_count` is a `skipped` entry carrying `PATTERN_BELOW_MIN_COUNT`, not a refusal. A run reports its trace id in an optional `run_trace_id` property (default its own node id); a blank one is refused. WIRE-REGEN: `FailureIngestResult.skipped` is a new reply field; `medulla/generated/models.py` is hand-maintained and carries no failure-ingest model, so no edit there.

## Correction refusals and receipt read-back (R702.4, R702.5)
Decision: the three refusals are raised in the handler before `commit_correction` plans anything, in this order: the verified `corrector` role, `OUTCOME_SELF_REPORTED` (actor equals producer), then the R129 invariant gate (`check_rule_against_invariants`) over the candidate rule, read from the tenant's published `RuleInvariant` components in the Agent Library. The candidate rule is identified by the correction's derived rule id on the correction's target class. Another tenant's invariants are never read. `Get` answers only when all four nodes of the receipt are visible and carry it; otherwise `CORRECTION_NOT_FOUND`, so another tenant's receipt reads as absent. The L3 tests drive the served dispatch in the served-tests crate (the correction and failure-pattern refusals, receipt read-back and gap evidence), with `VerifiedRequestContext::verified_for_test_with_roles` (test-only: `cfg(test)` or the `test-support` feature) carrying the `corrector` role; the stored invariant is published into the tenant's Agent Library under a persist directory. The Python served test sends `corrector`.

## Learn-stage hot-path proofs (R701.6, R702.6)
Decision: the L3 journey tests live in the served-tests crate beside the other Learn-stage served tests, because `FailureIngest` and `CorrectionRecord` return a planned batch that only the router commits; the h-decide crate cannot stand up the commit path (FQ-R707.6, a test moves to a crate that can host it, never down a level). The nightly groups `decide/failure_patterns` and `decide/correction` run the same journeys through `dispatch_verified_request` in `benches/decide_budgets.rs` and use the R178 default budgets. Both groups seed their graph through the served `CreateGraph` and `BatchUpdate`, so the bench holds no private writer.
## Comparative space revision is durable and observed (R139.4, R139.6)

The space revision a comparative request binds is a stored per-(tenant, space) counter. The semantic store's generation stamp is process-local and restarts, so it is only compared with the stamp last observed for that space: an observation that finds a different stamp advances the stored revision by one (revision written first, then the stamp, so a crash between them advances once more and never misses a write). Observation happens where the engine produces or consumes the pin: a served vector-ranked `UnifiedQuery` (`record_comparative_query`) and the decide-time pre-read of a comparative request. A served read-only `ComparativeSpaceRevision` returns the revision the next observation would yield without writing. A restart advances the revision once (conservative: old pins go stale, never the reverse), and no client writes a pin.
## DE-R156.5: step types are part of the compiled program
`ProgramStep` gains `input_types` and `output_types` (lists of `TypeRef`, skipped when empty so programs compiled from run traces keep their digests). The skill compile copies the draft step's declared types into them, so the program digest covers step types and the L3 golden test asserts them beside order, edge labels and the error edge. The three golden digests are recomputed by an independent oracle. `COMPILER_REVISION` is `r156.5` because the same draft now compiles to different bytes.

## DE-R156.3: where a compiled skill program is stored

`Decide` compiles a skill draft and answers `FamilyAnswer::SkillWorkflow`; it writes nothing. The program is stored by `DecisionLog` as `RunRecord::SkillWorkflow { draft, policy }`: the engine re-checks and recompiles the draft, so a caller never supplies compiled bytes, and the key is the R135.3 key `run_record/compiled_program/skill:<digest>`. `ProgramLookup` therefore needs no second read path. `DecisionCommit` has no artifact hook and stays the commit of sealed decision records. The draft wire bound is `MAX_DRAFT_STEPS` (128) above the `program.max_steps` knob so `SKILL_WORKFLOW_TOO_LONG` is a registered refusal and not a decode failure. External actions are those not prefixed `internal.`.

WIRE-REGEN needed for R139.6: `Method::ComparativeSpaceRevision` and the `SkillWorkflow` family answer are new wire shapes; the gate refreshes the generated sender and the wire vectors. The skill program travels as `FamilyAnswer::SkillWorkflow` inside `Executed.family`, the one family field (DE-EXECUTED-FAMILY-SHAPE), not a field of its own.

## Executed carries one family field (merge note)

`Executed.family: Option<FamilyExecuted>` replaces the per-family fields `topology`, `thought`, `context_selection` and `answered`. `FamilyExecuted` keeps the optional `resolution` and `evidence` the former `AnsweredFamily` sealed, so capability designation, load set, usage guidance, team and concentration answers seal unchanged. The record's premises from the family are added once, before the registry's premises; no second field and no second premise path exists.
## DE-R156.5: the premises of a skill workflow compile
A compile seals four premises under the subject `skill_workflow`: the document digest the request states (class `Claim`), the program digest the pure compile derives (class `Proof`), the step count and the compiler identity (both `Proof`). They are computed in `conclude` and carried as `family_premises`, sealed by the family's `premises` hook like the program-store family. The compiler identity is the pair `COMPILER_ID`/`COMPILER_REVISION` in `medulla_decision_plan::plan::skill_workflow`, so the recorded program digest names the compiler that produced it; the revision changes when a draft would compile to different bytes. The record class stays `Claim`: an advisory answer is capped at a claim (DE-ADVISORY-CLASS-CAP) and the document premise is a claim anyway. The golden digests in the test are SHA-256 over the compact JSON of the program with an empty `program_digest`, computed by an independent oracle (FIN-R013.2.6 approach), not by the compiler under test. The program carries each step's types (DE-R156.5 step types), so the test asserts order, edge labels, the error edge and the types.

## DE-R156.6: the served journey for a skill draft
The Python test drives the wire client: `Decide` (`skill_workflow_compile`), `DecisionLog` `run_record` (`skill_workflow`) and `Decide` (`program_lookup`) with one helper, `skill_workflow_run_record_op`, in `medulla/decision_client.py` that builds the op dict like the other op helpers; no new client method. The `decide/skill_workflow` bench group belongs to R178.1.

## R174.8.3.1 to R174.8.5: drift refresh execution

- **One write executes a plan.** `LearningWrite::RefreshDrift { logical_graph, plan_digest }` loads the scheduled plan, re-embeds the nodes of the plan's region node types once (batched by `generation.batch_nodes`) and swaps every shard of the plan to its next generation. Both new writes are `Govern` class, so a caller without `admin:decision-head` receives `ACCESS_DENIED`. A plan already refreshed returns its recorded receipt, so a replay embeds and swaps nothing.
- **A shard swap is the `Refresh` event of the shard monitor machine.** The monitoring shard returns to `Warming` with a fresh reference window and generation + 1, under the registry lock that `Discover` reads under, so one response names one generation per shard. `Discover` reads the signals once at query start (before candidate gathering), pinning the generation for the whole response. The first generation of a shard is 1; only a swap adds one.
- **The per-shard pointer is the durable truth.** `drift-shard:<graph>:<shard>` is moved by `stat_pointer::activate` (compare-and-set) to `<graph>/<shard>@<generation>`, qualified by the plan digest. A pointer naming another generation than the monitor serves, or a lost compare-and-set, refuses `SHARD_SWAP_CONFLICT` before any live generation moves; all shards are checked before the first embedding.
- **Policy.** `RegisterDriftPolicy` stores one `DriftPolicyNode { logical_graph, region_budget }` per graph (replacing the previous). A graph without one abstains `DRIFT_POLICY_MISSING`; a plan above the budget refuses `REFRESH_REGION_BUDGET`.
- **Signals are premises.** `EvaluateDrift` captures each firing kind as a `DriftSignal` (value and threshold on Q16, window since the first evaluation of the reference, reference generation `<graph>/<shard>@<generation>`) in the stored `ScheduledRefresh`; the receipt repeats them.
- **Open:** R174.8.3 itself (RecordOutcome feeding the monitor and the firing plan submitting the generation cycle) is not built here; R174.8.3.1 builds on its existing scheduling test.
- **R174.8.6 hot-path proof.** A served embedding write reports the persistence shard of the graph that holds it, and a drift monitor is keyed by tenant, graph and shard. The L3 journey therefore drives four shard ids of one graph through the same commit-path port and the served `EvaluateDrift`, `RegisterDriftPolicy`, `RefreshDrift` and `Discover`; the L4 journey runs the engine with four durable shards and writes four graphs on four distinct shards through the client (placement is per graph, the one authority), so each graph is one monitored shard. The L3 journey uses the engine's own embedder width (no endpoint configured), so the served refresh re-embeds with the configured embedder. Budgets are two groups in `benches/decide_budgets.rs`, `decide/retrieval_learning/drift_monitor_update` (2 µs p99 at `d = 1024`) and `decide/retrieval_learning/drift_shard_evaluation` (5 ms), with their group budgets in `benches/baselines/decide.json`. `medulla/generated/models.py` gains the three drift write variants by hand (WIRE-REGEN); the wire vectors need a refresh at the gate.

## R038.2: tool-action admission reads the recorded trust mark from a named graph

The question names the graph holding the content (`graph` param) and the content node (`trust_mark_ref`). `serve` opens that graph through the caller's access check and row-level filter (the `disclosure_view` precedent), so a mark the caller may not see is as absent as one that was never written and abstains `TRUST_MARK_MISSING`; a foreign tenant is refused `ACCESS_DENIED` before any read. The mark is the `trust_mark` node property of the content mark stamp (SRC-AUTH-R011.3) with the closed values `trusted` and `untrusted`; any other value counts as no readable mark. An unknown action class is a malformed parameter, so it refuses `PARAMETER_INVALID` rather than registering a second code. The verdict is advisory evidence of class `Observation` bound to the content node.
## R033.2: schema mapping family
- **Declared properties only.** A property's datatype is a fact the caller declares (`datatype` text on the option); a graph or library candidate source yields ids without datatypes, so those sources are not scored by this rule and use the shared ladder.
- **Policy knobs.** The three weights and `accept_min` are decision-policy knobs (`knob_families/schema_mapping.rs`, `DecimalMicros`), read from the policy the request resolves and held to range; the score is integer Q32 arithmetic.
- **One premise path.** The family's own premise (`mapping:<column>=<property>`, at the rule's class) travels as a `FamilyPremise` in `Executed.family_premises`, which the family's `premises` hook seals beside the generic premises; any later family that needs a conclusion-derived premise reuses it.
- **One kernel (DE-R033.2.1-ONE-KERNEL).** The family calls the kernel already on the train (`schema_mapping::rank`); this branch adds no second scorer and only the `schema_mapping.accept_min` knob beside the existing weights.
## Denial allowance table: machine, layout step and write path (R113.3.1.1)

- The allowance lifecycle is `DenialAllowanceMachine` on the core machine contract: `Issued` is the initial state a denial creates, `Consumed` is terminal, and the one edge is `Take`. `Issue` creates the initial state (idempotent while `Issued`) and a consumed allowance refuses it, because a tombstone is never reset.
- The new table changes the Agent Library layout, so it ships as a declared predecessor generation (`AGENT_LIBRARY_BEFORE_RETRY_ALLOWANCES`, frozen digest, recorded fixture) with an offline upgrade that creates the table empty. The earlier MCP catalog generation upgrades straight to the current layout, so it also creates this table.
- Writes are admitted Agent Library pack writes carrying the verified mutation context, so each is replay-checked and ledgered; the tenant is the context's tenant.

## Retry after a capacity denial (R113.3.2, R113.3.3)

- **The request names the denied decision.** `DecisionCommitRequest.retry_of` carries the denied record id. The commit consumes that denial's allowance before it writes anything else; a repeat of a stored record is a replay and consumes nothing, so a transport retry never burns the allowance.
- **A retry grants nothing.** A commit that carries `retry_of` and is itself denied issues no allowance, so one denial allows exactly one further decision, never a chain.
- **Allowance writes are their own admitted writes.** The issue and take events each bind a fresh Agent Library context from the verified request, with a nonce hashed from the request's nonce and the action and an idempotency key suffixed with the action. They never reuse the commit's nonce, which the record write consumes, and a retried request replays instead of conflicting.
- **Unknown and foreign are one refusal.** A denied decision the verified tenant holds no allowance for answers `ACCESS_DENIED`, whether another tenant owns it or it never existed, so the answer confirms nothing.
- **The allowance is part of the ABORT transaction (DE-R113.3.2-ALLOWANCE-ATOMIC).** The allowance owner joins the coordinator transaction as a participant. The denial stages the allowance on the commit's Agent Library reservation (an `admission-abort-allowance:<txn>` row naming the denied decision) before the coordinator decides; `resolve_admission(Abort)` writes the `Issued` row in the same owner transaction that releases the reservation, and a COMMIT leaves the staged row inert. A crash between the durable ABORT and the resolution is finished by the request's replay: `begin` answers `CERTIFICATE_DECIDED_ABORT` and the handler applies the durable ABORT to the reservation, which applies the allowance. Resolution is idempotent, and a consumed allowance is never reset. The staged row is a new key kind in the existing artifacts table, so no stored layout changes.
- **Codes.** `RETRY_ALLOWANCE_EXHAUSTED` and `RETRY_ALLOWANCE_NOT_ISSUED` are registered in the `topology_enforcement` refusals family.
## R154.4: where the tenant capacity is read and counted
`memory.tenant_max_bytes` limits what the engine stores for one tenant, so it is a registry knob in `knob_config.rs` (Tunable, bounds [1 MiB, 1 TiB], default 1 GiB) with a `knob-table.md` row, and the decision-plane `memory` table no longer declares it (one knob, one declaration; `memory.entry_max_bytes` stays there). The served `MemoryRemember` admission reads `knobs().memory_tenant_max_bytes`; the served test installs a low value through `load_knobs` and drives the real dispatch. `admit_remember` sums the stored node blob sizes of the tenant's memory nodes on every write, so the count is derived from the store and no separate counter exists to drift or restart. A batch is refused whole when its new bytes would lift the total above the cap, and the refusal is the registered `MEMORY_CAPACITY_EXCEEDED` in the `memory` table.

## R141.104: where the gate lives and what it reads (superseded by the router arm in the row)
The gate is in the route crate (`medulla-handler-graph`), because `medulla-handler-decide` depends on it and a route cannot call upward. `DecisionEval` stores every memory-change evaluation under its receipt digest in the tenant's decision artifacts (one write with the job row), and the gate reads only that row in the caller's tenant, so another tenant's digest reads as absent and refuses `MEMORY_RECEIPT_REQUIRED` without confirming it exists. A discard receipt refuses `MEMORY_RECEIPT_NOT_ADMIT`; an admit bound to another candidate digest or head refuses `MEMORY_RECEIPT_STALE`; a receipt for another record or change kind never counts. A record with no snapshot head has head revision 0, the baseline a first-write receipt measures. The gate runs inside the commit closure, so the head read and the write are one step.

## R154.2: how the scaling limit is enforced
The `decide/memory_scaling` bench loads N, 2N and 4N facts through `MemoryRemember`, measures `MemoryRecall` p95 at each size and writes `scaling` samples to the budget report. `cargo xtask decide-budgets` computes the growth per doubling, `(p95_large / p95_small)^(1 / log2(size ratio))`, and fails above `scaling_limits.<group>.max_growth_per_doubling` (2.2).

## R141.104: wire shape regeneration
`Method::Consolidate` gained `admit_receipt_digests`, so `MethodConsolidateParams` in `medulla/generated/models.py` carries it (one line, mirroring the Rust variant) and the graph-domain wire vector for `Consolidate` changes. The vectors are computed at test time and rewritten by the repo's own switch; the train runs `MEDULLA_WRITE_VECTORS=1 cargo test -p medulla-capabilities --test wire_vectors` to refresh `tests/fixtures/wire_vectors/graph.json` (and its `sha256` row), then the vector test without the switch.

## R617.3: how a committed transcript thread reaches memory
A thread is projected after its envelope commits, from the committed thread and message nodes, so the memory records always describe what the graph holds. The records are written through the served `MemoryRemember` (gateway commit, tenant byte cap, durable replay) rather than inside the ingest envelope, because memory writes are gateway-routed and a mutation batch does not carry them. Record ids are `<session>#<source message id>`, so replaying a batch is idempotent. Records carry no embedding; recall ranks them by keywords until the semantic index embeds them.

## R617.2: dialect parsing and where its test lives
Transcript dialects are parsed by `medulla_document::parse_transcript`, which reads the fields the R800.1 parser table names for each dialect (two dialects are line-delimited and two are one JSON document) and keeps the message text, since memory projection needs it and `TranscriptTurn` carries only a digest. A message without its own timestamp takes the source file's modification time, which the caller supplies. `medulla-work-types` cannot depend on `medulla-document` (the latter depends on crates that depend on the former), so the per-dialect L1 test lives in `medulla-handler-graph`, which can reach both (FQ-R707.6); the projection-only test stays in `medulla-work-types`.

## R617.3: the proof drives the served route
The named L3 proof is a served Python test: it submits the `transcripts` batch through `SourceIngest` and reads the records back through `MemoryRecall`, so the route's own wiring, the gateway commit of `MemoryRemember` and replay are all exercised. The h-graph test of `remember_thread` stays as the projection-level case, including another tenant.
### R617.4 and R617.5: held records and prune reports

`Maintain` and `EvictBelow` carry a `tenant` that the gateway checks against the request's verified tenant (`PARAMETER_INVALID` on a mismatch), because durable replay sees only the logged method and the report must be the same node on replay. The pass examines only that tenant's memory records (a node with no owning tenant stays in scope, as before); a pass always writes its report, also with zero candidates. A repeat of the same pass takes the next sequence in its node id. `GraphTxn::forget` and `evict_below` skip a node with `legal_hold`; held ids appear in the report with the registered `RETENTION_LEGAL_HOLD` code, defined once in `medulla-work-types` and registered in the `memory` refusal table. The L3 tests live in the served-tests crate, which can stand the served dispatch up. Wire change: a wire-vector refresh is needed (`MEDULLA_WRITE_VECTORS=1 cargo test -p medulla-capabilities --test wire_vectors`).

## R617.6: what "recalls it under a budget" means for a chat log
Transcript records carry no topics, so a topic covering set has nothing to cover. The budgeted recall of a chat log is `MemoryRecall` with `prime_session`: the session's records come back as mementos, each within `memory.memento_token_cap`, covering every turn once in source order. The nightly group `decide/memory_ingest` times parse plus the served `MemoryRemember` of 10,000 turns (a fresh conversation per sample, so each sample is a real write); `p50_ms` shares the 1.5 s ceiling because the row names only p99, and `peak_mib` is 96.
## Memory refusals (R651.4)

Decision: a foreign tenant's record on `MemoryRemember` refuses `PARAMETER_INVALID` (never `ACCESS_DENIED` and no tenant-specific code: admission reads no stored state, and a write naming a foreign record answers as an absent one), and a foreign tenant's stored record reads as absent. `MEMORY_ENTRY_TOO_LARGE` measures the encoded node blob (`node_blob`), the bytes the node would store, against knob `memory.entry_max_bytes` (default 65536). `MEMORY_LIVE_REFERENCE` belongs to the hard-removal chokepoint `GraphTxn::forget(delete = true)`: a node with an inbound edge from a live (not `forgotten`) node stays and is reported in `live_referenced` by `evict_below` and `maintain`.

## Trajectory pruning reads the engine's trajectory store (R651.2.3)

Decision: `MemoryRecallRequest` carries only `trajectory_id`; trajectory entries are never client input. `recall` reads the `:Trajectory` and its ordered `:Step` nodes from the graph (written by `StartTrajectory` and `AppendStep`) and maps each step to a `TrajectoryEntry`: the step id, the `importance` in its structured action, and the earlier step ids in its action `references`. Why: trajectory state is engine state, so a client-supplied list would be a second, unauditable source of truth. A trajectory is visible only when its stored `tenant` resolves to the caller's tenant scope; another tenant's trajectory and an absent one are refused with the same `MEMORY_REQUEST_INVALID` text, so recall never confirms existence. A step without a valid importance or with non-id references refuses the recall rather than being skipped.

## Episodic-to-semantic promotion threshold (R651.7)

Decision: the `Consolidate` route counts the episodes of a request that names a `pattern_key` and refuses a group below knob `memory.promote_min_support` (default 3) with `MEMORY_SUPPORT_BELOW_THRESHOLD`, before the commit writes anything. The count is the number of episode ids sent, the unit of the knob; a consolidation without a `pattern_key` is a plain consolidation and is not counted. The graph client gains `consolidate` so the served proof drives the real route.


## R651.6: where the served journey tests live and what the bench measures
The L4 journey `tests/memory/test_consolidate_served.py` reads the receipt helpers from the shared support module `tests/_memory_receipts.py` (moved out of `tests/decide/test_memory_change_admission_served.py`), because the gated `Consolidate` route takes the current admit receipt and those helpers produce it. The nightly group `decide/memory_consolidate` loads 10,000 entries of 384 dimensions through the served `MemoryRemember`, then times `MemoryRecall` with `include_plan`; its budget (p50 25 ms, p99 120 ms, peak 96 MiB) is in `group_budgets` of `benches/baselines/decide.json`.

## R651.7: the support threshold is checked before the receipt gate
The promotion support check runs in the `Consolidate` interception ahead of the admit-receipt gate, so a below-threshold group is refused without a receipt and a group at the threshold still needs the current admit receipt (R141.104). The served test obtains the receipt the same way the gate's own test does.
## R617.7: where the participant record lives

The participant record sits in `medulla-work-types` beside the memory records it serves, declared in that crate's `lib.rs`; `medulla-types` has no memory module. The slug is a validated newtype whose decoder refuses a bad slug, so a wire record cannot carry one. `kind` and `represents` are checked by `Participant::validate`: a person or agent carries `represents`, an object carries none. The core ontology defines `:Participant` under `bfo:0000004` beside `:Person` and `:Agent`; the shape `:ParticipantShape` states both rules. The served write (R617.9) uses the same `validate`.

## R617.8: speakers, memberships and the participant workspace

`TranscriptMessage.speaker` is a slug string because `medulla-source-types` cannot depend on `medulla-work-types`; ingest validates it as a `ParticipantId` and refuses an invalid slug. The `hasParticipant` edges ride the one batch that commits the thread (`write_thread`), one per distinct speaker stamped with that speaker's first turn, so no second write call exists. The participant node IRI uses the thread connector as its workspace. `membership_edges` is the pure projection over a `ConversationRecord` that the edge writer and the unit test share the rule with. `Membership` rows and the edges persist through R617.9's `AddMember` for a participant added outside a transcript.

Design call (DE-PARTICIPANTID-IN-TYPES): `ParticipantId` and its `ParticipantIdInvalid` error are defined once in `medulla-types/src/participant.rs`; `medulla-work-types` and `medulla-source-types` import it, so `TranscriptMessage.speaker` is an `Option<ParticipantId>` and the slug is validated by the constructor when the message is decoded. `ParticipantError::InvalidId` wraps `ParticipantIdInvalid`.
## R652.9: how a claim carries a perspective and how a reader is bound

`ParticipantId` is defined in `medulla-types` (`participant.rs`, beside the participant refusal table) because the claim types live there and cannot depend on `medulla-work-types`; the participant record in `medulla-work-types` imports it. A claim stores its perspective as the properties `subject` and `observer` (`system` or `participant:<slug>`), and `ClaimRecord.perspective` is read back from them. `claim_visible_to` is one pure function over a `ReaderView`: a claim with no perspective is visible as before; otherwise its observer must be the reader's or `system`, and every session its evidence names must be in the reader's visible set (`None` means every session, used by the default system reader). `Get` is the only read path today and calls it; a claim the view excludes answers `PARTICIPANT_NOT_VISIBLE`, and another tenant's claim still answers `CLAIM_NOT_FOUND` because instance ids derive from the verified tenant. The view derives from the verified principal, never a request field: `resolve_reader_view` reads the tenant graph (`tenant_graph`) for the participant nodes whose `actsAs` lists the principal and the thread nodes each `participatesIn` (the shape R617.9 writes; its names are constants beside the participant record). `Get.as_observer` only chooses among the participants the principal acts as, and a name it does not hold refuses `OBSERVER_NOT_PERMITTED`. An unbound principal reads as the system observer over no session. A foreign-tenant node never binds. R651.9's `resolve_scope_sessions` later narrows the set; it does not add a second filter. `ParticipantId` has one definition (`medulla-types`); a copy in `medulla-work-types` from another branch is removed when the branches meet. LAYOUT-REGEN and WIRE-REGEN: not needed (no stored layout or wire vector change).
## R617.9: served participant writes

`Method::Participant` follows the `AssistantProfile` shape: it is gateway-routed, each operation is admitted against the stored graph and commits one node upsert or one edge, and a replay that changes nothing commits nothing. The router needs no separate arm, so the row names the gateway route instead of a data-plane arm.

Design calls. A participant node is keyed by its IRI and stored under the verified tenant scope; only a principal in the stored `acts_as` reads or updates it, and any other principal reads the same non-disclosing `PARTICIPANT_NOT_VISIBLE` as for an absent one. A change of `represents` is refused with `PARTICIPANT_KIND_INVALID` together with a change of kind, because both are immutable and the row names one code for the pair. `AddMember` and `SetObservation` find the session through its transcript thread and read the participant in the workspace that thread names (the thread's connector, as ingest writes it). A new participant may name other principals in `acts_as`; the creator needs to be in it to add the participant to a session. `PutScope` is owner-only, and the session limit is read from the decision knob `participant.scope_max_sessions` (its default), so the limit has one definition. The scope and observation types live in `medulla-types/src/memory_scope.rs`, so `PutScope` and `SetObservation` ship with this row; R651.9 adds `resolve_scope_sessions` wiring on `MemoryRecall` and R651.10 adds the derivation targets, and both depend on this row. `ObservationConfig.participant_id` is the `medulla-types` `ParticipantId` (DE-PARTICIPANTID-IN-TYPES); the participant record keeps the `medulla-work-types` one until the reviewed move lands.

WIRE-REGEN needed: `Method::Participant` and its four result kinds change the wire vectors and `medulla/generated/models.py` (edited by hand in this change).
`ParticipantId` is defined in `medulla-types` (`participant.rs`, beside the participant refusal table) because the claim types live there and cannot depend on `medulla-work-types`; the participant record in `medulla-work-types` imports it. A claim stores its perspective as the properties `subject` and `observer` (`system` or `participant:<slug>`), and `ClaimRecord.perspective` is read back from them. `claim_visible_to` is one pure function over a `ReaderView`: a claim with no perspective is visible as before; otherwise its observer must be the reader's or `system`, and every session its evidence names must be in the reader's visible set (`None` means every session, used by the default system reader). `Get` is the only read path today and calls it; a claim the view excludes answers `PARTICIPANT_NOT_VISIBLE`, and another tenant's claim still answers `CLAIM_NOT_FOUND` because instance ids derive from the verified tenant. The visible set is named by the caller until R651.9 (`resolve_scope_sessions`) and R655.2 (the `acts_as` check) bind it to the verified principal; those rows replace the `reader` field's session list, they do not add a second filter.

## R655.1: participant memory wire types
`ParticipantAnswer.abstained` is `Option<ParticipantAbstain>`, a closed enum in `crates/medulla-types/src/participant_memory.rs`, because `AbstainReason` is defined in `medulla-decision-types`, which depends on `medulla-types`; reusing it would create a cycle. Its one reason, `NoGroundedClaims`, carries the registered code `NO_GROUNDED_CLAIMS` that R655.2 abstains with. `ScopeRef` is defined once in `memory_scope.rs` (R651.9 extends that file with `MemoryScope` and the resolver). The round-trip vectors are built in process by the L1 test and compared with an independent second build; no vector file is committed. WIRE-REGEN: the hand-maintained Python mirror (`ARBORA-OPS-R897.1`) is tested against the same builders.

### R651.9 / R651.10: scope and observation settings

Design calls. A scope or observation node id carries the verified tenant (`memory_scope:<tenant>:<id>`, `observation_config:<tenant>:<session>:<participant>`), so a bare id never collides across tenants and another tenant's scope reads as `SCOPE_NOT_FOUND`, the same refusal as an unknown id (no existence leak). Sharing is an explicit `shared_with` set on the scope, written only by the owner; the read check is owner or a member of that set. `MemoryRecall` resolves the scope once through `participant_surface::resolve_scope_ref` over the session ids of the caller's tenant records, so a scope never widens a read; a record with no session id is outside every scope. `derivation_targets` takes one `DerivationInputs` struct and reuses the claims `ObserverRef`; the flag pair table lives in the function. Wire: `MemoryScope.shared_with` and `MemoryRecallRequest.memory_scope` change the wire; models.py is edited by hand and the wire vectors need the WIRE-REGEN refresh at the gate.

### R617.9: the L3 proof drives the served dispatch

The named L3 test lives in `medulla-server-served-tests` (the crate that can stand up the server; FQ-R707.6) and sends every operation as a signed request through the real dispatch, under the verified tenant and principal, then decodes the wire result. One engine serves one verified tenant, so the cross-tenant case is a request signed for another tenant, refused `AUTH_TENANT_MISMATCH` before any handler runs, with the first tenant's participant unchanged afterwards; the principal-level negative is `PARTICIPANT_NOT_VISIBLE` for a principal that does not act as the participant. The in-process admit-then-apply test stays in `medulla-handler-graph` as `participant_ops_admit_and_apply_in_process`, which carries the per-scope isolation of the stored nodes and is not the row's proof.

## R655.2: claims are graph nodes
A claim's text and its evidence turns are stored on the claim: `ClaimRecord.subject_text` is set by `Propose`, and each `Evidence` carries `turn_ids`; `ClaimRecord::turn_ids()` lists them in evidence order, each once. Turn ids live on the evidence (already assigned by the `record_evidence` event) so the chart gains no key. After every `Propose`, `Advance` and `RecordEvidence`, `handle_claims` commits the `Claim` node (`claim:<tenant>:<claim_id>`: state, subject text, subject and observer, session ids, turn ids) to the tenant graph through the durable mutation path as an upsert, so a retry converges and a repeated `Propose` re-upserts it. A tenant with no graph holds no participants, so nothing is written for it. The ask plans over label `Claim` like any graph read.

## R655.2: ask about a participant
`Method::ParticipantRead` `Ask` self-routes in `dispatch_method_scoped_graph_methods` to the verified tenant's own graph (`tenant_graph`), where claim nodes are committed (R655.2 claim nodes), so participants, memberships and claims are read from one graph whatever graph the request envelope names. The graph-ops handler `participant_ask::handle_participant_ask` refuses a subject or observer that is not a stored participant of the caller's tenant with `PARTICIPANT_NOT_VISIBLE`, resolves the reader view with `resolve_reader_view` (`OBSERVER_NOT_PERMITTED` when the principal does not act as the named observer), and keeps the `Claim` nodes of its tenant scope that are about the subject and pass `perspective_visible_to`. `claim_visible_to` now delegates to that one function, so the record and the graph node apply the same rule. The reader view resolves over the stored participant shape (a `Participant` node with its JSON under the tenant scope, sessions from the `hasParticipant` edges of transcript threads); the earlier resolver in `medulla-handler-decide` read a property shape the participant surface never writes, so it is deleted and `Claims` reads through the same function. The `Claim` node now also carries `tenant_scope`, the key every participant-surface node uses, and the label and node-id helpers live in `medulla-types`.

The planner and the plan run through one new `QueryApi` seam method, `plan_read_only_rows`, implemented in `medulla-handler-query/src/query/read_only_plan.rs` with `handle_nl_query_plan`, `ServedPlanLegs` and `run_unified_off_lock`; no planner is added. The graph handed to it is narrowed to exactly the visible claim nodes, so the planner is grounded on them only and no plan can reach another node. Rows are node ids; each matched claim contributes one cited sentence (its `subject_text`), at most `participant.ask_max_claims`. A question longer than `participant.ask_question_max_chars` is `INVALID_ARGUMENT`. Knob defaults are read through `participant_knob`, like `participant.scope_max_sessions`. `as_of_ms` of the question does not narrow claims: a claim node carries no valid-time stamp, so there is nothing to compare it with.

The L4 Python test proves the wire round trip, the abstention and both refusals; the cited answer needs a configured planner, which a live server only has when one is injected, so the cited answer is proven by the L3 served test (EchoPlanner, two tenants in one store). Wire: `Method::ParticipantRead` and its bodies are mirrored by hand in `medulla/generated/models.py`; WIRE-REGEN vector refresh needed.
## Hot-path proof for the route pipeline (R035.751)

- **The journey declares its 64 specialists; the learned stage is a real head.** Declared options are the route family's rule-stage input, so the journey declares `spec-00` to `spec-63` (the `MAX_DECLARED_OPTIONS` cap; a 65th is refused at construction). The learned policy is the shared ladder run with a published, evaluated listwise head (`rank_tests::published_head`) whose one feature, `signal`, favours one specialist, so the third stage answers with a real head and not an abstention.
- **Stage order is proven by contexts.** History is keyed by the question's context digest, so the journey writes the same proven team under the no-turn context and under the short-turn context: the short turn still takes the fast path (lowest-id fast-path specialist), the unstated turn takes team reuse, and a turn past the bound with no history reaches the head.
- **The bench times the same request.** Group `decide/route` runs the 64-specialist request twice per sample, a short turn (fast path) and an unstated turn (ladder, no head), against the R178 default budgets. Team reuse needs a stored history, which a bench fixture does not write; its cost is the history read the L3 journey covers.
## R157.5: where the quality evidence fields live
The sealed delegation artifact is `StoredDelegation`; it already holds the window, the submitted threshold and the `DelegationAdmission` verdict. The evidence the row lists (metric name, minimum value and observation count actually compared, every `delegation.*` knob as `knob:<name>=<value>`, evidence class `Claim`) is added to that one stored artifact rather than to `DelegationAdmission`, because the knob values and the effective threshold belong to the sealed record, not to the verdict. A submission without a threshold judges by the knobs; its artifact then names the metric `quality` and the knob values it compared. The artifact is new on this branch, so no stored-layout upgrade step applies.

## R161.5/R161.6: correction binding evidence and journey (decision)
The sealed record holds exactly eight claim premises, one per bound value, with the subjects `binding_trace`, `binding_fix`, `binding_test`, `binding_before_revision`, `binding_after_revision`, `binding_before_outcome`, `binding_after_outcome` and `binding_decision`. Facts follow the family convention `binding:<name>=<value>`: trace, fix and test carry `<id>@<digest>`, the revisions carry their hex digest, and the two outcomes are read from the receipt that names each revision (not from list position), as `passed` or `failed`. The decision premise is `binding:decision=admit_correction`. The earlier `correction:*` facts are replaced by these names (one premise set, no second one). An abstention seals no binding premise: nothing was admitted. Two equal revisions are a `BINDING_CHAIN_BROKEN` case, since the test cannot have run before and after. The bench group `decide/correction_admission` is the one `benches/decide_budgets.rs` already declares for every family (R178.1).

## R162.5/R162.6: field shielding evidence and journey (decision)
Premises keep the spelling on main: `shielding:step=<step id>`, then one `shielding:allowed=<path>` per released path and one `shielding:withheld=<path>` per withheld path. All are claims from `params.field_shielding`, so the record class is `Claim`. The declared depth is not a premise: `release_projection` reads the depth limit from the pinned policy, and the policy digest binds it. No `shield:*` or `shielded` name exists.

## R163.3/R163.4: graph intake family (decision)
A graph-intake question declares the one option `resolve_intake`; the sources ride in `intake_sources` and the graph they resolve against in `graph`, opened by `stat_decide` through `family::intake_view` under the graph ACL and the row-level filter (the same shape as `command_view`). Without a `graph` param the family resolves against an empty view, so a graph source refuses as an unknown authority; filesystem sources need no graph. The answer is advisory with one option per resolved source in request order, sealed `ResolutionKind::Constraint`; no body is read. `resolve_graph_reference` takes the caller's tenant: a node with another tenant's `tenant_id` is invisible, so another tenant's node and an absent node refuse with the same `GRAPH_INTAKE_RESOLUTION_FAILED` and an authority node of another tenant refuses as unknown (DECISIONS NO-EXISTENCE-LEAK). The three codes are `StatisticalErrorCode` variants and the family `REFUSALS` table lives in `decision::graph_intake` beside the model, as R161 and R162 do (the types crate holds the codes; `codes::FAMILY_TABLES` registers them). Resolution failures refuse the request (a typed wire error, nothing recorded) rather than abstain: a reference the caller cannot resolve is invalid input (DECISIONS DE-REFUSE-VS-ABSTAIN). An empty source list is a `PARAMETER_INVALID` refusal.

## R163.5/R163.6: graph intake evidence and journey (decision)
The `premises` hook derives each source's premises from the request's pinned sources, which is sound because `conclude` refuses any source whose resolved revision or digest differs from the pin. One premise per field: `intake:<n>:type`, `:authority` and `:revision` (graph only), `:query` (the path for a filesystem source) and `:digest`, subject `intake:<n>`. A graph premise is an `Observation` whose provenance is the observation `<authority>:<query>@<revision>`, naming the authority node (reused, not copied); a filesystem premise is a `Claim`. The record class comes from the generic `evidence_class`: the weakest premise, never stronger than a claim for an advisory answer. The nightly budget is the generic `decide/graph_intake` group of `benches/decide_budgets.rs` under the R178 defaults.
## Graph-summary expiry (R066.4)

- **The window is a `Fixed` decision knob read through the pinned policy.** `retention.graph_summary_expire_after` (default 90 d, range [1, 3650] d) is declared in `knob_families/retention.rs`. A knob-set revision can never move it because expiry cannot be undone; only a pinned policy sets it. The window runs from the retirement time (`retired_at_ms`), so an entry always passes compaction and retirement before it can expire.
- **Expiry deletes every row joined to the record.** The log entry, its evaluations, its abstention resolutions and its evaluator grant go in one owner transaction (`AgentLibraryStore::remove_decision_artifacts`), so no joined row outlives its record. The compact result's `expired` counter is per call, and a call is always one tenant.
- **Library-sourced entries never expire.** `due` returns before the retirement branch for an `AgentLibrary` candidate source, the same rule as R066.1.

## Soft-label Brier score (R100.101.2)

- **The kernel is pure and integer.** `weighted_brier` works in parts per million squared in 128-bit integers; the only rounding steps are the per-claim target `q` and the final score, both half to even through one helper. The score is returned as an integer `score_scaled` with its `digits`, never a float.
- **A duplicate prediction is an extra prediction.** Each required claim needs exactly one prediction, so a second prediction for the same claim refuses `GROUNDED_PREDICTION_EXTRA`, the same as a prediction for a claim outside the required set.
- **Missing votes are zero valid votes.** A required claim with no `ClaimVotes` row refuses `GROUNDED_VOTES_ZERO`; labelled votes never stand in for a prediction.
- **Only the digit count is a knob.** `grounded.score_digits` is declared in `knob_families/grounded.rs`; the rounding mode is a constant (half to even), not a knob.

## Ranking evaluation inputs (R100.100.1)

- **Digests are over content, hex only, order-independent.** The label and query digests are SHA-256 over the sorted lines of their content under a domain prefix, rendered as 64 lowercase hex characters (no `sha256:` prefix, as the row states). The corpus has no content in the request, so its digest is checked for shape and each run must report the same one (`RANKING_CORPUS_DRIFT`).
- **One input digest binds the settings.** `RetrievalRankingRequest::input_digest` covers the corpus, label and query digests, `k` and the evaluator revision; a run that echoes another value refuses `RANKING_SETTINGS_MISMATCH`, so a run made under other inputs cannot be scored against this request.
- **A query set above the knob refuses with its own code.** `RANKING_QUERY_SET_TOO_LARGE` is added beside the codes the row names, because `ranking_eval.max_queries` needs a refusal and no named code means "too many".
- **A run misses a query only by being incomplete.** `hits_at_k` counts an unranked query as a miss, but `check_request` refuses such a run first, so a served score never reflects a silent gap.

## Context search offsets (R100.100.3)

- **One normalization function serves the query and the document.** Normalization is NFC applied segment by segment, where a segment starts at each character with combining class 0. Whole-string NFC can compose across starters (Hangul jamo), which would break the segment map; using the segment form on both sides keeps matching exact and the map provable.
- **A match snaps outward to whole segments.** A normalized match that begins or ends inside a segment (for example the base letter of a composed accent) maps to the full original segment, so public offsets never split a character and always slice the bytes the `text_digest` names.
- **The map is proved, not trusted.** `validate_map` re-normalizes each original segment and compares it with its normalized range, besides checking order, contiguity, coverage, bounds and character boundaries.
- **A span past `context_search.max_span_bytes` refuses rather than truncates.** Truncating would break the guarantee that the context is the original text between the two offsets.

## Ranking and grounded evaluation wiring (R100.100.2, R100.101.3)
- **Both are `DecisionJobKind::Eval` jobs.** The job id is derived from (kind, tenant, key), so one idempotency key names one evaluation job whichever op submitted it; `Status` and `Receipt` reads need no new arm. Replay returns the stored job and another request under the same key is `IDEMPOTENCY_CONFLICT`.
- **Receipts carry their own premises.** The evidence premises are listed on the sealed receipt and covered by its digest. The `Decide` `premises` hook is not reused: an evaluation receipt is not a decision answer and has no weakest-class rule to apply.
- **Pins are checked against content, then against the store.** The request carries the content its pins name, so the handler recomputes each content-bound digest instead of trusting the caller. The corpus is not carried and is checked only against the store. The store row is a new key family (`grounded-pin:`) in the existing decision-artifact table written with the job in one owner transaction, so there is no layout change.
- **Grounded knobs are policy knobs.** `grounded.min_topic_support` and `grounded.min_valid_votes` join `grounded.score_digits` in `knob_families/grounded.rs` and resolve through the pinned decision policy (DE-R059.1-KNOBS).

## Context search served (R100.100.4)

- **Visibility comes from the one read chokepoint.** The handler reads the row-level-security snapshot of the caller and narrows it with `ReadScope::narrow` (tenant and visible units, with the read audit line) before it indexes, matches, counts or builds a cursor. A denied document is therefore absent from the view, and a test compares a world holding a hidden Document with a world holding a plain Note in its place: the two answers are equal, including `index_digest`, `query_revision` and the cursor.
- **Knobs come from the request's named policy.** The `context_search.*` knobs are decision-policy knobs (DE-R059.1-KNOBS), so the request gains `policy` (default: the engine policy) and the handler resolves it through the decision-policy seam, reading a pinned policy from the verified tenant's Agent Library. The served test pins a policy with `context_search.max_spans = 2` and sees the page capped at two.
- **The cursor pins the snapshot revision, not the authorization revision.** The cursor carries tenant, query digest (graph, query text, resolved n-gram width), snapshot revision and next span index, as the row says. A write moves the revision, so a cursor taken before it is stale.
- **`document_revision` is the snapshot revision.** The ontology declares no per-document revision property and the graph keeps none per node, so the span names the revision of the snapshot it was read at; the exact bytes are identified by `text_digest`.
- **`authorization_revision` reuses the change-feed helper.** One definition of the revision of a caller's authority (`authorization_revision(agent, scopes)`), not a second one.
- **A request tenant that is not the verified tenant refuses `ACCESS_DENIED`.** The graph read is always the caller's own; the field exists so a cursor and a result name their tenant.
- **Paging recomputes the search.** Each call walks the visible Documents and slices the page from the ordered spans; the cursor holds an index, not state, so a server restart or another node answers the same page.
- **The write lives in the router, the batch in the decision plane.** `medulla-handler-decide` cannot reach the graph gateway (`dispatch_graph_op` is in `medulla-server-graph`, which the decision crate does not depend on). `limit_stage::breach_batch` is a pure function of the committed record (node ids `breach:<record_id>:<rule_id>`, one `eg:breachOf` edge per node); the router arm of `Method::DecisionLog` commits through h-decide first and then submits that batch as one `BatchUpdate` through `dispatch_graph_op`, under the committing caller's own access. The write is therefore the ordinary durable, replicated, outbox-emitting graph write (DE-R174.9.8), and there is no second path around graph access control.
- **Idempotent by construction.** Every id is a function of the record id and rule id, so a retry (or a commit that replays because the record was already stored) upserts the same nodes. A commit whose graph write failed returns the refusal while the record stays stored; committing again replays the record and writes the observations. This is why the router writes the batch also when the commit answered `replayed`.
- **The signal node must exist.** The observation links to `signal_iri` with `eg:breachOf`. The write never upserts the signal node, because that could overwrite the type or owner of a node another writer owns; a missing signal is refused by the graph.
- **No `limit.graph`, no observation.** `limit.graph` is a guard-stage param (hidden from families like `guarded_action`). A request that names no graph still gets its breach abstention and its committed record; the observation is optional output, not a refusal.
- **The R131.5 test stands in the served-tests crate.** The row's L3 test goes through the router, which `medulla-handler-decide` cannot host (DECISIONS FQ-R707.6: move the test to a crate that can, never down a level). The test-spec binding that named a `medulla-compute` assemble test is replaced by the same path.
- **Refused entries and tiers are sealed, and replay re-derives them.** `PremiseRef.trust_tier` and `StatisticalDecisionRecord.refused_entries` are skipped on the wire when absent or empty, so existing records, digests and stored bytes are unchanged and no stored layout changes (no offline upgrade step). Replay runs the guard stages over the stored params, and now also compares the re-derived refused entries with the sealed ones, so an edited and re-digested record is refused as `DECISION_REPLAY_MISMATCH`.
- **R131.6 and R132.6 hot-path proofs.** The R131.6 journey (oversize order, committed abstention, queried observation) lives in the served-tests crate beside the R131.5 test because the observation read goes through the router (FQ-R707.6); its named test keeps the name the row used. The R132.6 journey extends the existing served `Decide` test with the `refused_entries` assertion, so one named test proves both the premise and the refused entry. Both rows also carry the Python served test the test-spec names, written against the raw `Decide` and `DecisionLog` wire. The bench groups `decide/limit_guard` and `decide/entry_trust` belong to R178.1.

## Pure-kernel refusals (R751.752, R752.752, R753.752)
- A kernel refuses with a typed code or the family abstains; nothing is both. Invalid input (a window above the bound, a malformed spread or hierarchy, a digest that does not match) is a refusal that writes nothing. Valid input the evidence cannot answer (an empty drift window, a budget that funds no replica, a class whose only outcomes are self-reported) is an abstention record with `AbstainReason::Family` and no answer (DE-REFUSE-VS-ABSTAIN).
- The kernels return the typed refusal text themselves, so the families pass it through and never wrap it a second time as `PARAMETER_INVALID`.
- An advantage over fewer than two steps, or over rewards with no deviation, is `REWARD_ADVANTAGE_UNDEFINED` instead of a silent zero.
- A step verification states the trace digest it binds to in the request; the verdict is accepted only when it equals the recomputed digest. A wire vector refresh is needed for `VerifyRequest.trace_digest` (WIRE-REGEN).
- An empty join is refused through the family's `precheck_declared`, because the generic declared-set check would otherwise answer `PARAMETER_INVALID` first.

## R014.100.2: size and ledger-cost objective levels

- The ledger run cost is a candidate fact (`observed_run_cost`) read by the one `CandidateFacts::from_entry` constructor from entry attributes, like size and adequacy, so a commit rebuilds the same facts the assembly read. A fact with no declared value is unknown, never zero.
- `UnknownCostRule::ExcludeWhenStrict` abstains the whole decision with `UnknownFact` naming the first legal candidate with an unknown value on a ranked size or ledger level; `RankBelowKnown` puts the unknown in the solver's unknown tier. The check runs only for the three new levels, so existing objectives and record bytes are unchanged.
- Equal candidates resolve by a last `component_id` level (coefficient 2^rank over the id-sorted distinct placed candidates), added only when a size or ledger level is ranked. Beyond 40 distinct placed candidates the coefficient range is exhausted and the solver's own deterministic order decides.
- Evidence premises read `objective:<level>=<value>` (class Observation, naming the revision that measured it), only for known values.
- Wire: `ObjectiveLevelKind` gains three variants (hand-edited in `medulla/generated/_shared.py`); WIRE-REGEN needed for the wire vectors.

## spec/f680b compile check (2026-11-13)
After three writer-check rounds the branch's own errors are fixed (assembly candidates indexed through `as_slice`, every `DecideRequest` literal carries `evidence_streams`). The errors left are in files this branch does not touch and appear identically on a train/next-only check in the featureless writer-check build: `medulla-handler-admin` (`service_grant`, `graph_schema_gateway`), `medulla-server-graph` `graph_pipeline/pipeline.rs:66` arity, and `medulla-handler-decide` modules declared without the `decide` feature gate. They are environment or train/next reds, not this branch's.
## Cost tie-break among near-tied route options (R039.2)

- **The tie-break is the route family's post-ladder `refine`.** The rule stages answer first; when the shared ladder ran, `RouteFamily::refine` applies `ladder::cost_tie_break` to an advisory score list. A calibrated act is licensed for its own top option and a rule-stage answer keeps its rule, so neither is re-chosen.
- **Rank lexicographically, not by weight.** The tie set is every option within `routing.cost_tie_epsilon` of the best score (a decision-policy knob, default 0.02, range [0, 0.2], converted to Q32); the lowest observed cost wins and equal cost breaks on option id. A tie set of one has nothing to break and needs no cost.
- **Cost comes from the usage ledger.** `fill_observed_costs` (beside `fill_outcome_rates`, route questions only) files the mean derived cost per call of the model an option names under `l5.observed_cost` (Q32 micro-units), keyed by the verified tenant. A model with no ledger row or no covering price gets no number; a tie-set option without one abstains `UnknownFact{field: l5.observed_cost}` naming the first such option in id order (R039.1).
- **Evidence and replay.** Each tie-set option with a cost seals `observed_cost:<option>=<micro-units>` (class `Observation`). A logged abstention replays through `replay_cost_tie`, which reads those sealed costs in place of the ledger, so the replay reproduces the answer.
- **Wire.** No wire change; the knob is declared in `knob_families/route.rs`.

## DE-R039.3: how a caller's route preference is honoured
The preference rides the existing post-ladder `RouteFamily::refine` hook with the R039.2 cost tie-break (one hook, one tie set). Legal means the ladder scored the option (a preference never widens the legal set) and its score lies within `routing.cost_tie_epsilon` of the best; a legal preference wins the tie before cost is consulted, so it needs no ledger cost. An illegal preference is not a refusal: the question is well-formed, so the options rank as before and the record carries `preference_not_honoured:<option>` under the registered code `PREFERENCE_NOT_LEGAL` as the premise subject (DE-REFUSE-VS-ABSTAIN). The preference is a claim (class `Claim`, provenance the request param). A malformed param refuses `PARAMETER_INVALID`. Both premises are read back by `replay_cost_tie`, so a logged record replays without the request. A rule-stage answer (fast path, team reuse) and a calibrated act are not advisory score lists and stand as they are.
## Trajectory ladder, paired verdicts and analyst synthesis (R134.12, R134.12.1, R134.13)
- The ladder, the synthesis findings and the plan digest travel as JSON text parameters, as the branch-outcome family does; no new typed-value variant.
- A ladder head is a `WeightedFeatures` head with two weights over `[width, depth]`, standardised with the head's own centre, scale and bounds, scored in Q32 and read from the caller's tenant only (a foreign pin names no component, so it refuses). It ranks the legal set only, so it never widens it.
- Trajectory ids carry the first 12 hex characters of the digest of the task digest, the snapshot digest and the chosen rung id: the choice is a pure function of the request, so a replay yields the same ids.
- An improvement claim rides on the ladder request and is checked against stored verdicts, so the stored `arm` verdict is the only proof of improvement. A verdict names its decision; a decision of another tenant is unknown, never forbidden (NO-EXISTENCE-LEAK).
- Synthesis refusals abstain (the row says each abstains with no recommendation); a malformed request still refuses `PARAMETER_INVALID`. `synthesis.min_citations` is a decision-policy knob.
- Open: R134.12.1's sentence that `DecisionFit` reads the stored verdicts as the ladder head's dataset is not built; the row is not in the trailer until it is.
## Graph row provenance replays by content (R121.2)
The store keeps no historical graph view, so "re-read the rows at `graph_version`" cannot rebuild an old snapshot. The record keeps `graph_version` as the write version the rows were read at (read just before the snapshot, so it never claims a later write), and the commit's verify-replay re-reads each recorded row from the caller's own filtered snapshot and compares class and source. A graph that moved on with the recorded rows unchanged still replays; a changed, relabelled or no-longer-visible row is refused `DECISION_REPLAY_MISMATCH`. An already logged record answers its repeat commit before this check, so idempotency survives later graph writes; `DecisionLog.verify` does not re-read graphs. Only an `Evidence`-labelled node that carries a `source` is an observation, and its source must be an IRI; a non-`Evidence` node with a `source` property stays a claim with no source IRI.
## Graph row provenance replays at the recorded version (R121.2)
Replay re-reads each recorded row AT `graph_version`, not from the live graph, so a graph that moved on (a row relabelled or removed) still reproduces the record. The graph keeps a version-indexed node history (`NodeHistory`, `crates/medulla-graph-core/src/graph/node_history.rs`): a write that replaces or removes a node records the prior image before it writes, the next version bump stamps those images with the new version, and the image at version `v` is the prior image of the first replacement stamped after `v`, else the live image. One history serves every reader; there is no second graph copy and no branch fold. Writers that record: `GraphTxn::add_node`, `remove_node`, `compare_and_set_fields`, and the reasoner's in-place edit through `GraphCore::record_prior_image`. `account_durable_version` lifts the counter to just below the authority before it bumps, so the stamp is the authoritative version.
Retention is the registry knob `graph.node_history_revisions` (default 200000, 0 keeps none); an image counts once and once more for each 1,280 bytes, so a graph keeps at most about 256 MB of earlier images by default. The knob is handed to the graph crate once by `knob_config::install` because graph cores cannot see the server crate. Dropping the oldest revisions raises a floor; a whole-image replacement (clear, snapshot replace, materialization adopt, `from_snapshot`) raises it to the image's version. A replay below the floor refuses `GRAPH_VERSION_RETIRED` and never answers from the live graph. A version above the graph's current one refuses `DECISION_REPLAY_MISMATCH`. Decision: a node absent at that version, or invisible to the caller in the image it had then (visibility derived from that image, the warm visibility index entry dropped), differs and is refused. Known limit: a snapshot taken between a write and its version bump can include that write under the earlier version; replay then conservatively refuses and the caller decides again. An already logged record answers its repeat commit before this check, so idempotency survives later writes; `DecisionLog.verify` does not re-read graphs. Only an `Evidence`-labelled node that carries a `source` is an observation, and its source must be an IRI; a non-`Evidence` node with a `source` property stays a claim with no source IRI.
Wire note: WIRE-REGEN needed for `StatisticalInputs.graph_rows`, `GraphRowProvenance`, `GraphNodeClass` and `PremiseProvenance::GraphRow` (models.py and _shared.py edited by hand). LAYOUT-REGEN is not needed: the node history is in-memory graph state.
## Harness config: the tool-subset solver certificate is stored in the sealed record (R128.9)
- **Stored beside the answer.** `HarnessConfigEvaluationEvidence` carries `tool_subset_certificate: Option<HarnessSolverCertificate>` (model digest, branch count, digest of the solver's own certificate). It is set exactly when the covering solve ran and its certificate verified; shell-only and no-required-capability questions run no solve and store none. The field is omitted from the wire when absent, so evidence bytes of records without a solve are unchanged and no stored layout changes.
- **`ToolSubset` is unchanged.** R128.9 names only the harness record; the standalone `tool_subset` question keeps its existing sealed shape.
- **R128.4 wording.** The pressure premise is expected tokens over the window and never depends on a threshold, so the row asserts it does not move; an earlier "changed pressure premise" wording was wrong and its removal narrows no proof.

## Harness config: assistant profile constraints (R128.16)
- **One read rule, read before the decision.** The profile is read in the serving path, ahead of the blocking decision, through `medulla_isolation::profile_access::visible_profile`, the same function the served profile store uses; there is no second share check. The profile lives in the graph the request's `graph` param names, and the reference is the profile id. An absent profile, another tenant's and one the caller may not read refuse alike with `PROFILE_NOT_VISIBLE`, so a refusal never discloses which case it was.
- **The family stays pure.** The read profile reaches the family through the execution context, so `decide_blocking` and replay take no async graph access and the `DecisionFamily` trait gains no hook.
- **Constraints only remove.** The allowlist intersects the declared candidates; it never adds a tool. An allowlist that leaves none abstains the action space with `PROFILE_TOOL_NOT_ALLOWED` as its missing fact (default: tool set, no tool) and skips the exact solve, so the abstention is not mixed with a coverage failure. Every removed tool carries a why-not premise with the same code.
- **Effective values are sealed.** The evidence's request body holds the model profile and usable budget after the profile was applied, so a record is read without the profile; the profile id and revision enter as the premise `profile:<id>@<revision>`.
- **Without the security feature the reference is refused.** The share check needs the RBAC evaluator, which is compiled only with `security`; a build without it refuses `assistant_profile_ref` as an invalid parameter and never reads a profile unchecked.

## harness_config answer carried in FamilyAnswer (R128.12)

The `harness_config` family adds no per-family field to the executed-decision type. Its evidence and
answer travel as `FamilyAnswer::HarnessConfig` and its premises through the shared `family_premises`
list (a premise may carry a provenance the family already bound, `FamilyPremiseSource::Bound`, and a
subject that is not a literal, so `FamilyPremise.subject` is a `Cow`). The record seals the evidence as
`inputs.harness_evaluation`, as before; `answer` stays empty for this kind.

R656.4 (named profile constrains the run): both entries read the profile through the one visibility rule the served profile store uses, so an absent profile, another tenant's and an unshared one refuse alike with `PROFILE_NOT_VISIBLE`. The Python served proof sits beside the other served `harness_config` journey (`tests/decide/test_harness_config_served.py`), which already seeds the task-class facts and the model profile it needs; the row text names that path.
## Harness config: replay re-derives from stored evidence (R128.13.1.2, R128.13.2.1, R128.13.2.2)
- **The declared options travel in the evidence.** The record keeps only the digest of the declared tool options, and the tool subset cannot be re-solved from a digest. `HarnessConfigEvaluationEvidence` gains `declared_options` (omitted when empty); the replay checks their digest against `candidate_source` before it re-derives anything, so the options cannot be swapped.
- **One derivation, two fact sources.** `derive_config` is the one function that turns body, options, facts and the pinned policy into the answer, premises and outcome. Decide reads the facts from the graph; the replay reads the profile again through the Agent Library at the pinned definition digest and takes the task facts (`shell_centric`, `task_token_upper_bound`, the plan-scaffold ablation) from the stored premises, because the graph is not replayable. Facts a reader cannot replay are therefore trusted exactly as far as their stored premise; the profile facts and every derived value are not.
- **What the replay compares.** The re-derived evidence (answer, certificate, options, request, profile pin) equals the stored evidence, the outcome equals the stored outcome, and the `harness_config.*` premises match both ways. The `knob:harness.*` premises are covered by the policy-digest pin, not re-derived.
- **Commit applies the limits first.** At the `DecisionLog` commit the evidence codec limits and then the replay limits run under the limits of the record's pinned policy, before any profile read or solve. The frame is the re-encoded evidence, since the wire body is already decoded when the handler sees it.
- **Advisory records are logged.** A `harness_config` record is advisory (nothing executed), and the log's generic rule that only acted, explored or abstained decisions are logged does not apply to it: its own replay decides, and the commit stores it so the configuration can be read back.
- **Codes.** `HARNESS_REPLAY_MISMATCH` (forged answer, changed premise, evidence on another kind, no evidence) and `HARNESS_REPLAY_LIMIT` ride `PARAMETER_INVALID` like the other harness codes.
- **Nightly budgets.** The report keys are p50/p99/peak, so the row's p95 budgets are held as p99 budgets (tighter). The evidence-codec refusal sub-benchmark reports as `decide/harness_evidence_codec_refusal`.

- **A harness_config decision carries its evidence in `Executed.family`.** The evidence of the three-part configuration is `FamilyAnswer::HarnessConfig` inside the one `FamilyExecuted` (DE-EXECUTED-FAMILY-SHAPE); the seal copies it into the record's `harness_evaluation` input and the replay re-derives and compares it. No harness-specific field exists on `Executed`.

## R146.6 and R147.6 served proofs
- Temporal basis (R146.6): the three clocks are node properties (`storage_ms`, `event_ms`, `narrative_ms`) the caller reads; the first pass is a storage-clock window, the fallback runs on the chosen event clock through the served UQL query (`BETWEEN`), which plans through the same operators `UnifiedQuery` runs. A sufficient first pass builds no fallback window, which the test also asserts.
- Distilled ranking (R147.6): the served test uploads 20 scores through `DecisionLog` `Learn`, ranks the 10 `Tool` nodes with `top_k` 3 and replays the batch to show idempotence. The cross-tenant case is a request naming another tenant, refused by the engine; the stored-score absence for another tenant is held by the Rust L3 `distilled_rank_tests.rs` (the served engine admits only its deployment tenant).
- The nightly group `decide/distilled_rank` (64 graph candidates, scores uploaded once, timed served `Rank`) is a function in `benches/decide_budgets.rs` registered beside `decide/task_plan_bounds`; it takes the default budgets.
## Trajectory decisions served on the plan (R140.104)

- **The decision rides on the plan, outside its digest.** `TaskPlan.trajectory` is skipped when absent, so a plan without a query keeps its bytes and its record digest; with one, the plan digest is the same (the executable body is unchanged) and the decision carries its own digests.
- **One extra parameter.** A `task_plan` request holds the proposal and at most one `trajectory` query; any other second parameter refuses `PARAMETER_INVALID`.
- **What an outcome record is.** The cited id names a committed decision-log record. Its revision is the number of stored outcome evaluations, so a new evaluation makes older citations stale; its digest is the committed record digest; no evaluation means no outcome and reads as absent. The result class is derived from the judged evaluations (all succeeded, all failed, else partial).
- **Tenant isolation never leaks existence.** The reader sees only its own tenant's rows, so another tenant's outcome is absent and refuses `BREADTH_HISTORY_INCOMPLETE` (breadth) or `PROJECTION_SOURCE_UNKNOWN` (projection). `BREADTH_HISTORY_FORBIDDEN` stays reachable for a visible row whose record claims another tenant.
- **Evidence is the weakest premise.** A plan with a trajectory decision takes the weakest class among all its premises; the task claims keep it `Claim`.
- **Sealed premises.** The kernel premises are appended to the record beside the plan premises; the decide stage hands them to `seal` as a parameter, not through `Executed`, which the family-hook merge owns.

## R140.105 trajectory journey
- The journey enters `Decide` through `handle_decide`, the handler the `Method::Decide` dispatch calls, with tenant and principal context (the h-decide crate has no router dependency; the router adds only admission, which the served Python proofs cover). "Read back" is the sealed record the call returns: its record digest recomputes, its decision digest is the answer's own, and deciding the same request again seals the same decision digest.
- Every refusal code of the four decisions is submitted once, and the cross-tenant negatives are another tenant's outcome record (invisible, refused as unknown or incomplete).

## R118.1.2.4: one dense value, not anchored at any prior

- The served agreement proof varies the graph prior and the caller retrieval weight and requires no reader to move. `learned_reliability` used to anchor the dense estimate at the caller's prior (`anchored_reliability`), so the value changed with the graph. It now returns the log's materialized estimate (the same mean and interval the `reputation` relation reports); `DecisionSource::learned_reliability` takes only the subject. The graph prior still stands for `Absent`, where the log holds nothing.
- The test lives in `medulla-handler-decide` (where the decision-log harness is) and reaches the two `Query` handlers by dev-depending on `medulla-handler-query` (no cycle: `medulla-handler-query` reaches the decide handler only through the server seam, which the test installs). The foreign tenant's history is written straight to that tenant's own rows; the engine's tenant-scoped store is what keeps it from the readers.
The served certification proof (R142.102) runs the real authenticated loopback engine of the task-plan served test. A stored attestation is read back by digest through the submission itself: a repeat of the same identities under a new run id returns the first attestation unchanged, so no second read operation exists. A republished skill is a new component revision, so the workflow dependency check reports `CERT_DEPENDENCY_STALE` for both the new and the old pin.
Answer-ranking premises name the retained set twice: inside the global-order premise (the whole retained list) and as one `answer_retained:rank=<n>` Definition premise per retained id, so a reader of the sealed record finds each retained candidate and each revision action as its own fact. The served proof (R134.109) commits the record through `DecisionLog` and reads it back by decision id; revisions exist only for the candidates outside `retain_top_k`.

## R174.8.4: the shard generation pointer is a graph node (decided)
The registry is in memory, so a restart emptied it and a plan scheduled before the restart could never match: every swap would have refused `SHARD_SWAP_CONFLICT`. The generation of a shard is therefore durable: one `DriftShardGeneration` graph node per shard, written in the batch that commits the swap. `DriftRegistry::swap_generations` takes the durable pointers read from that graph beside the plan's generations. Only when the node and the monitor are both absent does the plan's own generation stand as the current one. The write order is: verify, re-embed, swap the in-memory monitors, commit the pointer nodes; a failed commit leaves a swapped registry whose next restart reads the previous pointer, and a retry of the same plan answers `SHARD_SWAP_CONFLICT` only when the pointer already moved.

Decided later: the refresh receipt is a graph node written in the same batch as the pointer nodes, so no failure side has to be chosen (neither exists without the other).


## Knowledge factory and skill evaluation at scale: coverage record

Two published articles set the bar for this section. The first describes a knowledge factory: agents flag missing or wrong knowledge, a scheduled curator agent fixes it, and storage stays format-agnostic. The second describes skill evaluation at one million invocations a month. The tables record, for each point, the rows that already covered it and the rows added by this change. Rows added here are R708 to R715, R702.7, MEDULLA-ORCH-VOCAB-R817, MEDULLA-DURABLE-KERNEL-R876 and the linked rows in the other owners.

### Knowledge factory

| Point | Covered before | Added |
|---|---|---|
| Skills, domain knowledge and data-access guidance as three kinds | R156, R160, R167, R100 of typed packs (`MEDULLA-TYPED-PACKS-R100`), `MEDULLA-TYPED-PACKS-R801` (glossary), R177 (connector usage guidance), R176 (load set), `MEDULLA-UNIFIED-DATA-PLANE` (sources as virtual graphs) | R708.1 `KnowledgeKind`; R709.3 subject kind `KnowledgeEntry` |
| Agents flag missing or wrong knowledge with a suggested correction | R702 (human corrections only), R701 (failures to gaps), R703 (skill gaps) | R708 (flag record, dedup, state machine), R715 (always-on tool), MERISTEM-HARNESS-CYCLE-R093, ARBORA-OPS-R950, US-CONTENT-R012 |
| A scheduled curator reads sources, traces and flags and updates without contradiction | R653 (loop lease and gap market), R805 (revision lifecycle), R810, R654 | R709 (inputs, contradiction check, proposal, adoption), ARBORA-OPS-R951 and R958, US-CONTENT-R014 |
| Using agents only flag; the curator fixes | R129 (rules never contradict invariants) | R708.1 (flag is agent-asserted), R709.3 (only the curator proposes) |
| Format-agnostic storage | README rule 5 (one engine), `MEDULLA-TYPED-PACKS-R019`, R651 (one memory record) | none needed |
| Closed loop: doing the work reveals the missing knowledge | `ARBORA-ACCEPTANCE-R006.1` (closed loop on one node) | R709.7 (flag-to-fix latency and recurrence), R709.6 (served journey) |
| A renamed column is flagged, a human fixes the text, the night run updates both skills | R702 (correction), R701 | R709.6 (proof of this exact case) |

### Skill evaluation at scale

| Point | Covered before | Added |
|---|---|---|
| Three-stage progressive loading | `US-CONTENT-R001.3`, R100 of typed packs, `PIPE-PAGES-R004` | US-CONTENT-R011, MERISTEM-HARNESS-CYCLE-R094 |
| One repository, three tiers, about 100 always-on | `US-CONTENT-R001.2`, `US-CONTENT-R002` | R714, US-CONTENT-R011.2 |
| One install path, layered configuration, personas | `ARBORA-HARNESS-PLUGINS-R001` to R011 (R002.3 one door per harness) | ARBORA-HARNESS-PLUGINS-R013, R014, R714.4 |
| Find-skills, quality score, peer recommendations | R172, R829.1, `PIPE-PAGES-R023` (static grade) | R713.5, R713.6, ARBORA-OPS-R954, US-CONTENT-R013 |
| Telemetry events with no prompt text and twelve measures | R125, R801, MERISTEM-HARNESS-CYCLE-R070 | R713, MERISTEM-HARNESS-CYCLE-R091, ARBORA-OPS-R953, ARBORA-HARNESS-PLUGINS-R012 |
| Spec first, recompiled when the model changes | R156 | US-CONTENT-R009, R712.3 |
| Skill linter: numbered steps, verification, recovery table | `PIPE-GATES-R016.115`, `PIPE-PAGES-R023` | US-CONTENT-R010, PIPE-GATES-R016.120, R016.121 |
| Eval mix of 5, 80 and 15 percent | R813, R702, R053 (gold set) | R711.1, R711.2 (mix knobs) |
| Healthy pass band, 100 percent suspicious | none | R711.2, R711.5 |
| Judge calibrated against a human set | R024 (calibration utilities for classifiers) | R711.4 |
| Outcome and trajectory scored apart | R140 (trajectory refinement) | R711.2, MERISTEM-HARNESS-CYCLE-R098 |
| Clean-room sandbox | none | MERISTEM-HARNESS-CYCLE-R099, R711.4 |
| Ablation with a blind judge and a noise band | R654 (paired rollouts) | R712, MERISTEM-HARNESS-CYCLE-R100 |
| Cost per invocation as the session-cost delta | R801 (usage ledger) | MERISTEM-HARNESS-CYCLE-R092, R713.1 |
| Cost levers: code over model, cheaper worker, load-time script, background polling, no connector file in skills | R135 (compiled programs), R039 (cost-aware routing), R137 (context budget), MERISTEM-RUN-R009 | MERISTEM-HARNESS-CYCLE-R095, R096, R097, US-CONTENT-R011.3, ARBORA-HARNESS-PLUGINS-R015 |
| Papercuts: structured friction reports through a seven-step flow | R701 | R710 |
| PR comments and rejections feed the eval set | R702 | R702.7 |
| A/B and canary for skills | R805 (champion pointer), R805.2 (rollback) | R712 |
| Per-model compilation | none | R712.3 |
| Traces indexed by eval | R813 | R713.7 |
| Task router | R134, R172, R044 | none needed |

### Decisions

- The engine never calls a model. The curator and the judge are worker agents that send records to the engine, as `MEDULLA-INGEST-WORKER-R002.3` already states for ontology proposals.
- A flag is agent-asserted and never an independent outcome, so R016 (training on independent outcomes only) holds.
- Retention in R713.2 uses two 14-day windows. A measured retention definition replaces it if the first production window shows another need.
- The quality score of R713.5 shrinks the pass rate toward zero by a prior of 20 runs. The measured prior replaces the default.

## Comparison with composable operation programs and trained classifiers (rows R134.111.19 to R134.111.22, R614.2.5 to R614.2.7)

Web-Algebra composes operations as JSON programs with variables, a per-row iteration (`ForEach`), a bounded loop (`Iterate`, capped at 1,000 iterations) and a rule that two iterations must not update one URI. TrustGraph offers decision scoring (pick an option, score on an ordered scale, or give a yes or no with confidence), a classifier trained from labelled examples (Cloze), and agent patterns (ReAct, plan then execute, supervisor).

| Capability | Spec row | State |
|---|---|---|
| A program as a DAG of tool steps with bindings between steps | `MEDULLA-DECISION-ENGINE-R134.111.8` to `R134.111.13`, `ARBORA-RELEASE-R003.4.6` to `R003.4.10` | Covered |
| Per-item iteration over a step output | `MEDULLA-DECISION-ENGINE-R134.111.19` to `R134.111.22`, `ARBORA-RELEASE-R003.4.14` to `R003.4.17` | New |
| Two iterations must not write one target | `ARBORA-RELEASE-R003.4.15` (equal canonical arguments of a write tool) | New. The target is the argument set, because a tool does not declare its target. |
| Bounded data-dependent loop | none | Not adopted. A loop has no static bound, so the engine cannot validate it before the run. |
| Plan then execute, supervisor, fan-out | `MEDULLA-DECISION-ENGINE-R134.100`, `R135`, `R752`, `ARBORA-RELEASE-R003.4` | Covered |
| Pick an option, rank, calibrated scores | `MEDULLA-DECISION-ENGINE-R822`, `R174.7`, `MEDULLA-FEDERATED-QUERY-R652` | Covered |
| Classifier trained from labelled examples with a confidence floor | `MEDULLA-DECISION-ENGINE-R614.2.5` to `R614.2.7` | New. The existing classifier used stored centroids only. |
| Per-step effects and an ordering guarantee | `ARBORA-RELEASE-R003.4.14` (item order, one call at a time) | New |

Decisions. Items run one at a time in item order. The project leaves cross-iteration order unspecified, but a sequential order makes the effect journal and replay exact. The cost is lower throughput, which a later measurement may justify changing. The bounds of 256 items per step and 1,024 per plan are starting defaults.

Residual owner row. The harness that runs a plan lives in the meristem repository. Arbora runs the expansion inside its own step executor, so the harness sees one tool step. A harness-side iteration primitive is not needed for these rows.

## MEDULLA-DECISION-ENGINE-R173.8: the stored `tenant_id` is the verified tenant's scope

The gateway write path carries only the opaque tenant scope of the verified tenant, so the create op stamps that scope as `tenant_id`. The row said "verified tenant", which the served test read as the raw tenant string and failed on. The row now says scope. The concentration question carries the raw verified tenant, so it compares both sides as scopes (a scope maps to itself) and sees an edit created through the served op.

## Review

- Author: the medulla-split spec pass (the crate-split path and readiness edits)
- Reviewer: independent-review-split-A
- R-1: R801.9 was checked against `usage_groups`, `usage_watermark`, `GroupAcc`, `UsageGroupBy`, `UsageGroupRollup`, the currency `PARAMETER_INVALID` and its five tests. All hold; the Outcome is shortened. Closed by: MEDULLA-DECISION-ENGINE-R801.9
- R-2: R829.4 was checked against `catalog_rank_feature_schema`, `handle_agent_component`, the Python mirror and both tests. All hold, and its `n/a` cells are true. Closed by: MEDULLA-DECISION-ENGINE-R829.4
- R-91: A stale proof can keep a node conforming. Closed by: MEDULLA-DECISION-ENGINE-R652.16
- R-92: A hostile export can crash the engine. Closed by: MEDULLA-DECISION-ENGINE-R652.18
- R-93: A receipt can read as a current proof. Closed by: MEDULLA-DECISION-ENGINE-R652.17

## Grounding

- Entry point: `crates/medulla-server-router/src/dispatch/router/decision_plane.rs:283` (`dispatch_decision_methods`) serves every decision method of this spec.
- Entry point: `Method::Decide` at `crates/medulla-server-router/src/dispatch/router/decision_plane.rs:367` reaches `handle_decide` (`crates/medulla-handler-decide/src/decide/stat_decide.rs:87`).
- Entry point: `Method::AgentAssemble` at `crates/medulla-server-router/src/dispatch/router/decision_plane.rs:294` reaches `handle_agent_assemble` (`crates/medulla-handler-decide-admission/src/decide/assemble.rs:25`).
- Entry point: `Method::DecisionCommit` at `crates/medulla-server-router/src/dispatch/router/decision_plane.rs:355` reaches `handle_decision_commit` (`crates/medulla-handler-decide-commit/src/decide/commit.rs`).
- Entry point: `Method::DecisionFit` and `Method::DecisionEval` at `crates/medulla-server-router/src/dispatch/router/decision_plane.rs:389` and `:401` reach `crates/medulla-handler-decide/src/decide/jobs.rs:12` and `:30`.
- Entry point: `Method::DecisionLog` at `crates/medulla-server-router/src/dispatch/router/decision_plane.rs:470` reaches `handle_decision_log` (`crates/medulla-handler-decide/src/decide/log.rs:11`) and then `handle_log` (`crates/medulla-handler-decide/src/decide/stat_log_serve.rs:568`).
- Caller: `serve` (`crates/medulla-handler-decide/src/decide/stat_decide.rs:188`) calls `decide_blocking` (`crates/medulla-handler-decide/src/decide/stat_decide.rs:699`).
- Caller: `decide_blocking` calls `execute` (`crates/medulla-handler-decide-ladder/src/decide/stat_executor.rs:409`), which picks the family through `for_kind` (`crates/medulla-handler-decide/src/decide/family/registry.rs:104`).
- Kernel: the statistical ladder `decide` lives at `crates/medulla-decision-stats/src/decision/ladder.rs:243`.
- Kernel: the exact solver `solve` lives at `crates/medulla-decision-policy/src/solve/search/mod.rs:33`, and its verifier at `crates/medulla-decision-policy/src/solve/verify/mod.rs:27`.
- Kernel: assembly runs `assemble` (`crates/medulla-compute-assemble/src/assemble.rs:170`) and `decide_one` (`crates/medulla-compute-assemble/src/assemble/conclude.rs:190`).
- Kernel: off-policy evaluation runs `evaluate` (`crates/medulla-decision-stats/src/decision/evaluate.rs:271`).
- Contract: the record version check `DecisionRecord::checked` lives at `crates/medulla-decision-types/src/decision/record.rs:452`.
- Contract: the one refusal taxonomy registers family tables in `module_tables` (`crates/medulla-decision-types/src/decision/code_registry.rs:305`).
- Config: every decision knob family registers in `REGISTRY` (`crates/medulla-decision-run-types/src/decision/knob_families.rs`).
- Data store: decision artifacts persist once through `store_once` (`crates/medulla-handler-decide-ladder/src/decide/stat_log_reader.rs:95`).
- Data store: the evaluation receipts come from `serve_eval` (`crates/medulla-handler-decide-learning/src/decide/stat_jobs.rs:758`).
- Existing rows: `MEDULLA-DECISION-ENGINE-R001` (ladder), `MEDULLA-DECISION-ENGINE-R010.100` (refusal taxonomy) and `MEDULLA-DECISION-ENGINE-R001.101` (family registry).
- Cross-repo rows: `ARBORA-OPS-R053.3` consumes the retrieval plan of `MEDULLA-DECISION-ENGINE-R029.3`.
- Cross-repo rows: `MERISTEM-HARNESS-CYCLE-R007.1` consumes the step verdict of `MEDULLA-DECISION-ENGINE-R121.100`.
- Cross-repo rows: `MEDULLA-SRC-AUTH-R011.2` and `MEDULLA-REPO-INGEST-R006.1` feed `MEDULLA-DECISION-ENGINE-R038.2` and `MEDULLA-DECISION-ENGINE-R826`.
- Ranking entry: the `Decide` question registry (`crates/medulla-decision-types`). Consumer MEDULLA-NETWORK-DESIGN-R001.7.
- Proof standing: `crates/medulla-epistemic/src/claims.rs:38` (`proof_standing`), `:52` (`receipt_standing`).
- Validation: `crates/medulla-shacl/src/validate.rs:40` (`validate`), `crates/medulla-shacl/src/report.rs:34` (`ValidationResult`).
- Worker admission: MEDULLA-PLACEMENT-R002.1 and R002.4.
- Cross-repo row: CONN-LEAN-MCP-R010 (the proof export).

## Assumptions

- A-1: Every decision method enters through one router arm. Status: resolved-by-fact `crates/medulla-server-router/src/dispatch/router/decision_plane.rs:283`. Decision: rows name this arm as the head of each caller chain.
- A-2: Each question kind has exactly one family. Status: resolved-by-fact `crates/medulla-handler-decide/src/decide/family/registry.rs:104`. Decision: a new kind adds one family file and no second route.
- A-3: A refusal code reaches the wire only when a family table registers it. Status: resolved-by-fact `crates/medulla-decision-types/src/decision/code_registry.rs:305`. Decision: rows name registered codes, see D-3.
- A-4: A knob takes its value from the pinned decision policy. Status: resolved-by-fact `crates/medulla-decision-run-types/src/decision/knob_families.rs:12` (the `REGISTRY` of knob families). Decision: rows name the knob family, never a compiled constant.
- A-5: A row whose kernel exists but has no production caller is still undelivered. Status: decided D-1. Decision: the row keeps its chain and its delivery wires the caller.
- A-6: A row that names a bench group needs that group to exist. Status: decided D-2. Decision: the bench clause stays and its delivery adds the group.
- A-7: A served path may validate before the kernel and shadow kernel codes. Status: decided D-4. Decision: the served reading holds for the listed rows.
- A-91: An independent checker accepts the export format that the pinned toolchain emits. Status: decided D-91. Decision: the checker reads the format version of the export header and refuses an unsupported version. The first change measures compatibility with the pinned toolchain before the row lands.
- A-92: A hostile export can crash or exhaust the checker. Status: decided D-91. Decision: the checker runs only as a bounded worker process.

## Gap sweep

- crud: MEDULLA-DECISION-ENGINE-R615.7
- consumers: MEDULLA-DECISION-ENGINE-R029.3
- config: MEDULLA-DECISION-ENGINE-R179.4
- docs: MEDULLA-DECISION-ENGINE-R063
- observability: MEDULLA-DECISION-ENGINE-R902
- security-privacy: MEDULLA-DECISION-ENGINE-R057
- performance: MEDULLA-DECISION-ENGINE-R178.3
- deploy: MEDULLA-DECISION-ENGINE-R067
- non-goals: n/a: the spec fetches no web pages and serves no admission or auth, which arbora owns
- crud: MEDULLA-DECISION-ENGINE-R652.17
- consumers: MEDULLA-DECISION-ENGINE-R652.17
- config: n/a: knobs are in R652.18
- docs: n/a: the spec documents the change
- observability: n/a: no new trace event beyond the rows
- security-privacy: MEDULLA-DECISION-ENGINE-R652.17
- performance: MEDULLA-DECISION-ENGINE-R652.17
- deploy: n/a: no deployment change
- non-goals: n/a: other owners file their parts

## Contradictions

- same-repo: C-1 to C-10 compare rows with the code they cite.
- cross-repo-index: C-11 and C-12 come from the cross-repository row index.
- constitution: C-2 conflicts with article R-III, which needs a named benchmark per row.
- ecosystem-boundaries: none found; every row keeps facts and decisions in this repository, and the Python client only builds requests.
- C-1: These rows name a production caller that the code lacks: R085.1, R085.2, R089, R092, R090.1, R093.1, R113.1, R179.4, R180.8, R617.2.2, R617.2.4, R650.2.2, R651.2.2, R651.2.3, R653.2, R700.2, R700.3, R801.4, R831.4, R168.5. Only tests call each kernel today. R801.4 names `USAGE_NEGATIVE_COUNT`, which only a test-called check emits. R168.5 has no served read today. For R831.4 only `revoke_profile_use` lacks a caller, because `DecisionCommit` already reaches `release`. Resolution: decided D-1.
- C-2: These rows name a bench group or fixture the bench file lacks: R035.751, R136.7, R137.6, R137.12, R138.6, R139.6, R650.6, R653.6. Resolution: decided D-2.
- C-3: These rows name a refusal code that no family table registers, or that the served path rewraps: R036.103, R128.13.1.1, R128.13.1.2, R128.13.2.1, R128.13.2.2, R134.111.16, R179.8, R814.4, R831.3, R901. Resolution: decided D-3.
- C-4: These rows name kernel codes that a served pre-check shadows: R704.2, R803.4, R803.7, R035.750.1. Resolution: decided D-4.
- C-5: R037 says a resolution never re-enters as an observation. The code gives a human resolver `Observation` (`crates/medulla-handler-decide-ladder/src/decide/stat_resolve.rs:41`). Resolution: decided D-5.
- C-6: These rows state rules the code computes differently: R100.102.2, R144.4, R153.4, R158.2, R826. Resolution: decided D-6.
- C-7: These rows read sources or params the code does not use: R158.3, R158.7, R172.5.1, R174.7.4. Resolution: decided D-7.
- C-8: These rows refuse where the code hides or only logs: R150.3, R150.4, R655.3, R801.9, R617.8. Resolution: decided D-8.
- C-9: These rows specify behaviour the code has not built yet: R001.101.2, R036.104, R038.2, R045.2, R067, R100.100.1, R128.12, R129.5, R134.9, R135.13, R139.4, R160.3, R162.1, R166.7, R172.12.2, R173.7, R174.7.2.1, R174.9.6, R175.2, R176.2, R650.5, R651.7, R651.8, R651.11, R654.2, R708.5, R709.3, R709.5, R710.2, R710.4, R713.7, R752.755, R803.8, R829.1. Resolution: decided D-1.
- C-10: These rows promise a deletion, rename or test the code still lacks: R138.101.1, R170.6, R175.5, R175.6, R178.3, R706.6, R805.10, R805.11, R814.8, R831.6. Resolution: decided D-9.
- C-11: R134.111.9 and R134.111.12 named consumer rows by identifiers that the index lacks. Resolution: resolved MERISTEM-RUN-R001.6.1 and MERISTEM-RUN-R001.6.2, the tool step and binding rows, now named in R134.111.12 and R134.111.9.
- C-12: R652.10 cites `MEDULLA-LEAN-JUSTIFICATION-R007`, which the index lacks. Resolution: resolved `specs/lean-justification-engine/requirements.md:11` defines that row in this repository.
- C-13: R753.750 says the verdict carries no uncertainty bound. The code has `StepCheck.interval` and the `Uncertain` outcome (`crates/medulla-decision-statistical-types/src/decision/trajectory_verdict.rs:134`). Resolution: decided D-11.
- C-15: R830.6 claims a loop in two writes, so a partial failure is possible. Resolution: decided D-12.
- C-14: R615.2.2 now states the merge-by-target rule of `crates/medulla-decision-stats/src/decision/writeback.rs:462`. Resolution: resolved MEDULLA-DECISION-ENGINE-R615.2.2, whose text follows the code.
- same-repo: none found
- cross-repo-index: none found
- constitution: C-91 below
- ecosystem-boundaries: C-92 below
- C-91: Constitution `R-I` says no second store, and the proof checker is a second process. Resolution: decided D-91. The worker holds no data, reads one export and returns a verdict.
- C-92: MEDULLA-LEAN-JUSTIFICATION-R001 says the engine never spawns the prover. A checker is not a prover and spawns no Lean process. Resolution: decided D-91. The `lean-boundary` gate still holds because the worker never calls `lean` or `lake`.

## Decisions

- D-1: The row text is the target. A missing production caller or unbuilt rule is the open delivery of that row. The row stays undelivered until a production caller and its bound test exist.
- D-2: Article R-III needs a benchmark per row, so the bench clause stays. The delivery of each listed row adds the group and its baseline entry.
- D-3: This is the target, not current behaviour: a code a row names is the wire contract. Today some listed codes are unregistered, or the served path rewraps them. The delivery of each listed row registers the code and returns it unchanged.
- D-4: The served pre-check holds. The served path returns `PARAMETER_INVALID` or sorts the input first. The kernel codes apply to direct kernel callers only. R803.7 also keeps the per-principal trace filter.
- D-5: The code holds. A human resolution enters as `Observation` and a model resolution enters as `Claim`.
- D-6: The code holds for each listed rule. A hard negative is a row the answer does not cite, ranked above a cited row. A refused charge leaves the meter unchanged. A span read may refuse after the table read. Thresholds compare in millionths. Allocation stays greedy by cost per paper.
- D-7: The code holds. Run adjustment reads `RunObservationWindow` nodes with param `run_id`. Rewards come from the store per question. The scope check covers non-graph scopes without a judged retrieval.
- D-8: The code holds. Recall filters an invisible note and never refuses. A failed card refresh only logs. A ledger without a watermark keeps the keyed read until a rebuild. A speaker outside the stored participants refuses the write.
- D-9: The row holds under the hard cutover rule. Its delivery removes the old name, restores the wire key or binds the named test.
- D-10: This row owns the producer side only. The consumer rows belong to the meristem repository. This row depends on none of them.
- D-11: The code and R121.100 hold. A verdict may carry an interval and answer `uncertain`.
- D-12: The loop claim writes the statechart state first and the loop record second. A failed record write leaves the state ahead. The delivery of R830.6 must make both one write, or reconcile the record from the state on read.
- D-13: A `Refuses:` list is a code list, not a sentence. R010.100.4 keeps all 20 of its codes.

## Alternatives

- Rewrite each row to match the code. Rejected: most gaps are unbuilt wiring, and the rows state the intended contract.
- Drop the bench clauses of unbuilt groups. Rejected: article R-III needs a named benchmark for every row.
- Add a parallel wire enum for harness replay codes. Rejected: R010.100 allows one refusal taxonomy with no parallel enum.
- Keep the unregistered refusal names as detail strings. Rejected: a caller cannot branch on a detail string.
- Re-check inside the engine process. Rejected: an untrusted export can exhaust memory or panic. The engine holds every tenant's data.
- Trust the connector receipt alone. Rejected: the receipt is believed, not `verified`. The level is shown as `receipt_only`.
- Run the Lean kernel again in the connector as the second check. Rejected: the same kernel is not independent.
- A SHACL-SPARQL constraint for the proof rule. Rejected: the SPARQL engine omits aggregates and `EXISTS`, and a named component is testable by its four messages.

## Review

- Author: spec-readiness author agent DE-F
- Reviewer: spec-readiness reviewer agent DE-R
- R-1: About 520 `symbol (file:line)` cites named a stale line or a moved file. Closed by: MEDULLA-DECISION-ENGINE-R059
- R-2: R169.7 placed the served arm in `stat_log.rs`, but it is `stat_log_serve.rs:174`. Closed by: MEDULLA-DECISION-ENGINE-R169.7
- R-3: R831.4 said no store method has a production caller, but `DecisionCommit` reaches `release`. Closed by: MEDULLA-DECISION-ENGINE-R831.4
- R-4: R180.8 did not say that no host publishes the mirrored schema body. Closed by: MEDULLA-DECISION-ENGINE-R180.8
- R-5: R029.1 cited a missing `conclude` and an unrelated `pinned_entry` in its caller chain. Closed by: MEDULLA-DECISION-ENGINE-R029.1
- R-6: R038.2 kept `require_supported_question_kind`, which the code no longer has. Closed by: MEDULLA-DECISION-ENGINE-R038.2
- R-7: R174.8.4 cited a missing authorization file for the method policy check. Closed by: MEDULLA-DECISION-ENGINE-R174.8.4
- R-8: R753.750 cited `step_verdict.rs` in the wrong crate. Closed by: MEDULLA-DECISION-ENGINE-R753.750
- R-9: R801.1 cited the usage module at a line past the end of the file. Closed by: MEDULLA-DECISION-ENGINE-R801.1
- R-10: About 50 clause sentences had more than 20 words. Closed by: MEDULLA-DECISION-ENGINE-R706.4
- R-11: Forty clauses ended with a double period. Closed by: MEDULLA-DECISION-ENGINE-R090.1
- R-12: R150.1 refused an empty user id but listed no code. Closed by: MEDULLA-DECISION-ENGINE-R150.1
- R-13: R140.104 listed `PARAMETER_INVALID` twice. Closed by: MEDULLA-DECISION-ENGINE-R140.104
- R-14: R134.110.4 omitted `TOP_K_OUT_OF_RANGE`, which its own text names. Closed by: MEDULLA-DECISION-ENGINE-R134.110.4
- R-15: R700.4 omitted the `PARAMETER_INVALID` refusal for a premise outside the pass. Closed by: MEDULLA-DECISION-ENGINE-R700.4
- R-16: R707.2 omitted `LEDGER_REVISION_CONFLICT` for a stale revision. Closed by: MEDULLA-DECISION-ENGINE-R707.2
- R-17: R653.8 claimed that two pure functions store their results. Closed by: MEDULLA-DECISION-ENGINE-R653.8
- R-18: R700.7 omitted `PARAMETER_INVALID`, and its authz cell gave no covering row. Closed by: MEDULLA-DECISION-ENGINE-R700.7
- R-19: R713.4 omitted `PARAMETER_INVALID` for a missing id, run or pseudonym. Closed by: MEDULLA-DECISION-ENGINE-R713.4
- R-20: R180.5 omitted `PARAMETER_INVALID` for a missing graph or a malformed table. Closed by: MEDULLA-DECISION-ENGINE-R180.5
- R-21: R134.111.16 omitted `CONTROL_STEP_INVALID` and `BINDING_NOT_DEPENDENCY`. Closed by: MEDULLA-DECISION-ENGINE-R134.111.16
- R-22: R710.3 omitted `FRICTION_GROUP_NOT_FOUND`. Closed by: MEDULLA-DECISION-ENGINE-R710.3
- R-23: R135.16.4 omitted the `PARAMETER_INVALID` lookup refusal its text names. Closed by: MEDULLA-DECISION-ENGINE-R135.16.4
- R-24: R830.6 omitted `PARAMETER_INVALID` for an empty loop id. Closed by: MEDULLA-DECISION-ENGINE-R830.6
- R-25: R830.6 claimed no partial failure, but a claim writes state and record separately. Closed by: decided D-12
- R-26: R801.4 names `USAGE_NEGATIVE_COUNT`, which no served path emits today. Closed by: decided D-1
- R-27: R146.4 omitted `PARAMETER_INVALID`, which its rule names. Closed by: MEDULLA-DECISION-ENGINE-R146.4
- R-28: R166.3 omitted `INVALID_ARGUMENT` for an inactive first registration. Closed by: MEDULLA-DECISION-ENGINE-R166.3
- R-29: R150.3 omitted the remember admission codes, and its migration cell was false. Closed by: MEDULLA-DECISION-ENGINE-R150.3
- R-30: R135.12 omitted `IDEMPOTENCY_CONFLICT` from `store_once`. Closed by: MEDULLA-DECISION-ENGINE-R135.12
- R-31: R168.5 named a served read that no `AgentComponent` arm offers. Closed by: MEDULLA-DECISION-ENGINE-R168.5
- R-32: R157.1 and R157.3 claimed a whole replace, but the stored artifact is decoded first. Closed by: MEDULLA-DECISION-ENGINE-R157.3
- R-33: R128.13.2.1 placed the harness replay on `DecisionCommit`; it runs on DecisionLog Commit. Closed by: MEDULLA-DECISION-ENGINE-R128.13.2.1
- R-34: R128.13.1.1 had the same wrong method in its trigger and caller chain. Closed by: MEDULLA-DECISION-ENGINE-R128.13.1.1
- R-35: R128.13.1.2 had the same wrong method in its trigger and caller chain. Closed by: MEDULLA-DECISION-ENGINE-R128.13.1.2
- R-36: R121.2 said `DecisionCommit` replays graph rows; DecisionLog Commit does. Closed by: MEDULLA-DECISION-ENGINE-R121.2
- R-37: R134.12.1 listed a Decide-only code and omitted three store refusals. Closed by: MEDULLA-DECISION-ENGINE-R134.12.1
- R-38: R066.2 named `DATASET_INVALID`, which only the restore read emits. Closed by: MEDULLA-DECISION-ENGINE-R066.2
- R-39: R051 listed `FORBIDDEN_COMPONENT_KIND`, which only the publish path emits. Closed by: MEDULLA-DECISION-ENGINE-R051
- R-40: R010.100.1 listed sample codes that its decode path never emits. Closed by: MEDULLA-DECISION-ENGINE-R010.100.1
- R-41: R077 tied `WITHDRAWN_NOT_ALLOWED` to a schema version mismatch. Closed by: MEDULLA-DECISION-ENGINE-R077
- R-42: Thirty-six matrix cells said `DecisionCommit` alone persists every record. Closed by: MEDULLA-DECISION-ENGINE-R017
- R-43: R100.101.3 gave a mitigation as its migration n/a reason. Closed by: MEDULLA-DECISION-ENGINE-R100.101.3
- R-44: D-3 read as current behaviour, though the code rewraps some codes. Closed by: decided D-3
- R-45: R010.100.4 lists 20 codes, which exceeds 20 words. Closed by: decided D-13
## Named run plans (R903)

A run request may name a plan, and the plan it selects (instructions and tool names) is a choice. The engine owns choices, so the catalog is tenant data and the selection is a `Decide` family; the harness applies the answer and holds no catalog (`MERISTEM-RUN-R019`).

## Grounding

- Entry point: `crates/medulla-server-router/src/dispatch/router/decision_plane.rs:112` (the `Method::Decide` arm) for `MEDULLA-DECISION-ENGINE-R903`.
- Caller: `crates/medulla-handler-decide/src/decide/stat_decide.rs:60` (`handle_decide`).
- Existing code: `crates/medulla-decision-types/src/decision/statistical.rs:204` (`StatisticalQuestion::LoadSet`), the family pattern R903 follows.
- Existing row: `MEDULLA-DECISION-ENGINE-R176.3` (the `LoadSet` family wiring).
- Cross-repo row: `MERISTEM-RUN-R019` (the harness applies the host's plan and refuses a named plan without a provider).

## Assumptions

- A-1: arbora's run decision provider asks this family for a named plan. Status: open. Arbora's `decide_run` returns the harness default plan today; an arbora row carries the call.

## Gap sweep

- crud: MEDULLA-DECISION-ENGINE-R903 (catalog entries are ordinary tenant nodes, one per revision)
- consumers: MEDULLA-DECISION-ENGINE-R903 (arbora `decide_run`, consumed by `MERISTEM-RUN-R019`)
- config: n/a: the row adds no knob
- docs: n/a: the seam is the generated `Decide` client
- observability: MEDULLA-DECISION-ENGINE-R902 (a committed decision emits its observer event)
- security-privacy: MEDULLA-DECISION-ENGINE-R176.3 (the family reads only the caller tenant's nodes)
- performance: n/a: one read of one plan's revisions
- deploy: n/a: engine code only
- non-goals: n/a: running the plan belongs to the harness

## Contradictions

- same-repo: none found for R903.
- cross-repo-index: none found; `MERISTEM-RUN-R019` is the only consumer.
- constitution: none found; the choice stays in the engine.
- ecosystem-boundaries: none found; the engine decides, arbora carries, meristem applies.

## Alternatives

- A plan catalog inside the harness. Rejected: a choice held outside the engine is a second decision path (`MERISTEM-RUN-R019`).
- A served method outside `Decide`. Rejected: the `Decide` families already carry tenant-scoped choices with evidence.

## Review

- Author: the ecosystem-fixes lane
- Reviewer: pending

## Grounding

- Revision lifecycle: `RevisionSubject`, `DefinitionKind` and the champion keys live in `crates/medulla-decision-policy-types/src/decision/held_out.rs:18`; the champion pointer read is the `pointer` arm of `MEDULLA-DECISION-ENGINE-R805.13` (`crates/medulla-handler-decide-ladder/src/decide/stat_pointer.rs`). `MEDULLA-DECISION-ENGINE-R805.16` adds the Concept, Shape and Mapping meaning subjects and the `history` read over the same store.
- Proposal evidence and review: `MEDULLA-DECISION-ENGINE-R817.1` stores evidence beside a row under `revision-keys:<revision_id>` (`record_revision_keys`, `crates/medulla-handler-decide-ladder/src/decide/stat_proposals.rs`); the human review is `MEDULLA-DECISION-ENGINE-R805.15`; the evaluation jobs are `MEDULLA-DECISION-ENGINE-R060` (`crates/medulla-handler-decide/src/decide/jobs.rs::handle_decision_eval`); feedback events are `MEDULLA-DECISION-ENGINE-R100.1`. `MEDULLA-DECISION-ENGINE-R817.2` closes the interpretation loop across these four.

## Competitive memory techniques: contradictions, closed intervals and episode provenance (R700.8, R700.9, R155.8)

A specialist memory engine keeps four times for each stored edge: when the fact started and ended in the world, and when the system learned and retired it. Its way to keep memory consistent is to let a language model read each new statement, pick the stored edges that it contradicts, and close those edges with the new statement's start time. Nothing is deleted, and a question about the past reads the edges that were open then. It also keeps each raw message or record as a first-class episode and links every derived fact back to it.

Our engine already stores the same four times on every node and edge, closes an edge without deleting it (`InvalidateEdge`, `SupersedeEdge`), reads both axes (`AS OF`), and seals conversation episodes. The three gaps are the join between detection and closing, the quality of detection, and the link from an episode to what it produced. This section records how the three rows close them and how the targets were derived.

## Grounding

- Entry point: `crates/medulla-server-router/src/dispatch/router/decision_plane.rs` (the `Method::BeliefRevise` arm) for `MEDULLA-DECISION-ENGINE-R700.8` and `MEDULLA-DECISION-ENGINE-R700.9`; the `MemoryRemember` and `SourceIngest` arms for `MEDULLA-DECISION-ENGINE-R155.8`.
- Caller: `crates/medulla-handler-decide/src/decide/belief_revise.rs` (`handle_belief_revise`) and `crates/medulla-handler-graph-gateway/src/graph_ops/memory_surface.rs`.
- Existing code: `run_pass` in `crates/medulla-epistemic/src/belief_revision.rs` finds opposed claim texts by token overlap and 13 antonym pairs; `crates/medulla-graph-core/src/graph/txn_edges.rs` closes and supersedes edges; `crates/medulla-decision-statistical-types/src/decision/resolve_conflict.rs` scores two candidates by source reliability times confidence; `Episode` in `crates/medulla-work-types/src/memory.rs` holds `CONTAINS` edges to records only.
- Existing rows: `MEDULLA-DECISION-ENGINE-R700.7` (records), `MEDULLA-DECISION-ENGINE-R828` (the conflict winner), `MEDULLA-DECISION-ENGINE-R155.1` and `MEDULLA-DECISION-ENGINE-R155.3` (episodes), `MEDULLA-DURABLE-KERNEL-R080.1` (edge close refusals).
- Cross-repo rows: `SCION-SOURCE-INGEST-R932` (the call-site verifier helper that consumes the question).

## Assumptions

- A-1: a fixture of 500 labelled contradicting statement pairs stands in for real traffic. Status: decided D-1. Decision: a seeded generator writes the pairs and the labels, so the numbers are repeatable; a measurement on live traffic replaces the targets later.
- A-2: the caller's model is right when the stub verifier is right. Status: decided D-2. Decision: the stub answers from the label, so the row measures the engine's use of a verdict and not a model's accuracy.
- A-3: a source without a stated reliability counts as 0.5. Status: decided D-3. Decision: the constant is named in the closing code, and equal scores abstain with `CONFLICT_UNRESOLVED`, so an unknown source never wins by default.

## Gap sweep

- crud: MEDULLA-DECISION-ENGINE-R700.8 (a closure edits two edge blobs and nothing is created or deleted)
- consumers: MEDULLA-DECISION-ENGINE-R700.9 (the caller's verifier helper) and MEDULLA-DECISION-ENGINE-R155.8 (the explanation read)
- config: MEDULLA-DECISION-ENGINE-R700.9 (two knobs with defaults, bounds and units)
- docs: MEDULLA-DECISION-ENGINE-R700.8, MEDULLA-DECISION-ENGINE-R700.9 and MEDULLA-DECISION-ENGINE-R155.8 (the capability rows)
- observability: MEDULLA-DECISION-ENGINE-R700.8 (closure metric and trace event) and MEDULLA-DECISION-ENGINE-R155.8 (produced-edge metric)
- security-privacy: MEDULLA-DECISION-ENGINE-R700.9 (a verdict of another tenant is ignored) and MEDULLA-DECISION-ENGINE-R155.8 (an episode of another tenant answers as unknown)
- performance: MEDULLA-DECISION-ENGINE-R700.9 (5 ms per new edge at 1,000,000 open edges), MEDULLA-DECISION-ENGINE-R700.8 (25 ms for the closing loop), MEDULLA-DECISION-ENGINE-R155.8 (10 ms provenance lookup)
- deploy: n/a: engine code and one additive wire change
- non-goals: n/a: running the caller's model belongs to the SDK

## Contradictions

- same-repo: R700.4 retracts a claim below a threshold and R700.8 closes an edge; the two act on different objects (claims and fact edges) and share no state.
- cross-repo-index: none found; `SCION-SOURCE-INGEST-R932` is the only consumer of the verifier question.
- constitution: none found; the engine calls no model and the verifier is the caller's.
- ecosystem-boundaries: none found; the engine decides and closes, the SDK holds the model call and no thresholds.

## Alternatives

- Let a model pick the contradicted edges inside the engine. Rejected: a replay would not give the same bytes and the engine holds no model.
- Close the older edge whenever a newer one arrives. Rejected: it loses the better-sourced fact when the newer statement is the weaker one; the fixture measures this case at 30 percent of pairs.
- Keep detection on claim text only. Rejected: two edges with one subject and one single-valued predicate share no tokens that the antonym table can match.

Target derivation. The 0.95 closing accuracy leaves room for the 5 percent of pairs whose scores fall inside `conflict.min_margin` and abstain. The newest-wins baseline scores zero on the 30 percent subset by construction (the newer statement is the weaker one), so the 10-point gate is a floor that a broken weighting still fails. The 25 ms closing budget adds one decision (at most 5 ms), one batch commit at the group-commit interval (at most 15 ms) and one ledger write (at most 5 ms). The 5 ms candidate budget is one adjacency read of a subject, about 20 comparisons and one nearest-neighbour search of 20 results. The 10 ms provenance budget is one reverse-adjacency read that may touch a cold page.

## Review

- Author: the memory-gap spec lane
- Reviewer: pending
## Alert case lifecycle (R704.12, R911)

## Grounding

- Entry point: `crates/medulla-server-router/src/dispatch/router/decision_plane.rs:112` (the `Method::Decide` arm) for `MEDULLA-DECISION-ENGINE-R911`.
- Existing rows: `MEDULLA-DECISION-ENGINE-R704` to `R704.6` (evaluate-only playbook triage), `MEDULLA-DECISION-ENGINE-R652` (claim lifecycle), `MEDULLA-ORCH-VOCAB-R811` (state machine core) and `MEDULLA-ORCH-VOCAB-R821` (governed action).
- Existing code: `crates/medulla-types/src/gap_machine.rs` (the pattern for `AlertCaseState`).
- Cross-repo rows: `ARBORA-MONITORING-R001` (receiver), `ARBORA-MONITORING-R006` (admission), `ARBORA-MONITORING-R007` (triage agent), `ARBORA-MONITORING-R005` (notification) and `ARBORA-OPS-R069` (no local incident authority).
- Failure mode: an alert path that ends at a missing tool leaves a firing alert with no agent started.

## Assumptions

- A-1: the governed action record of `MEDULLA-ORCH-VOCAB-R821` exists before row R704.12 is built. Status: decided D-1. Decision: R821 and `ARBORA-OPS-R945` live on the parked branch `spec/governed-actions`, which the gate cannot resolve, so the rows cite them in a `Cross-repo:` sentence and land after both.
- A-2: three verified successes is a safe promotion bar. Status: decided D-2. Decision: the knob `alert.auto_approve_min_successes` makes it tunable, and one failure always demotes the pair of playbook revision and target.
- A-3: a data-bearing target never auto-approves. Status: decided D-3. Decision: the flag comes from the inventory record of the target (`R704.17`), never from an alert label.
- A-4: the engine, not arbora, writes the outcome and holds the auto-approve policy. Status: decided D-4. Decision: `R911.4` and `R704.18`.
- A-5: a flapping alert needs a bound on reopens. Status: decided D-5. Decision: the knob `case.reopen_max` (default 3) in `R911.7`; the new case after the bound starts at level 1.
- A-6: a re-sending alert must not hold an escalated case open. Status: decided D-6. Decision: `age_out` counts from case open or the last state change, never from `attach`.
- A-7: the producer sends no root cause key. Status: decided D-7. Decision: medulla derives it (`R911.2`), and the scion-sdk verifier port reads case state through `R911.8`.

## Gap sweep

- crud: MEDULLA-DECISION-ENGINE-R911.4 (outcome nodes are created once and read by case id)
- consumers: ARBORA-MONITORING-R007 (the triage agent reads and applies events)
- config: MEDULLA-DECISION-ENGINE-R911.2 (page and escalation knobs)
- docs: n/a: the generated `Decide` client and the playbook guide carry the family
- observability: MEDULLA-DECISION-ENGINE-R911.1 (each edge is a structured transition event)
- security-privacy: MEDULLA-DECISION-ENGINE-R911.3 (approval needs a distinct approver; no raw payload is kept)
- performance: MEDULLA-DECISION-ENGINE-R911.2 (one token bucket update per event)
- deploy: n/a: engine code only
- non-goals: n/a: running a heal step belongs to the caller process identity

## Contradictions

- same-repo: `R704.4` refuses execute; `R704.12` adds the one approved path and keeps that refusal for every other request. Resolution: resolved `MEDULLA-DECISION-ENGINE-R704.4`.
- cross-repo-index: `ARBORA-OPS-R069` keeps incident writes in the engine; R911 keeps the case in the engine. Resolution: resolved `ARBORA-OPS-R069`.
- constitution: none found; the engine decides and the caller acts.
- ecosystem-boundaries: none found; medulla owns facts, decisions and heal execution records.

## Alternatives

- A case machine in arbora. Rejected: arbora owns no state machine for engine records (`ARBORA-OPS-R900`).
- Auto-approve every restart. Rejected: a restart of a data-bearing target is destructive, so it needs a person.
- Name the root cause by alert name. Rejected: three alerts of one fault would page three times.
- Let a case wait in Escalated without an exit. Rejected: a stale case would block every later alert of its key, so `R911.7` adds acknowledge, close and age-out.

## Review

- Author: the native monitoring lane
- Reviewer: independent spec red-team, 2026-12-18
## Long-running supervised runs (rows R133.9, R134.11.1, R121.101, R653.9)

Question: what makes a multi-hour, many-unit run finish correctly without a person watching, and where does each part live?

Findings, stated as capabilities and techniques:

- A hung run cannot report that it is hung, so the stall test is a question asked by the run's host. Time is a fact the asker supplies: a host that was suspended must subtract the suspended interval, or every resume looks like a stall. The test therefore takes the measured clock gap as an input and the threshold as a knob.
- A review by a fresh context at a fixed number of cleared steps and at a phase end limits drift in a long plan. Which steps are cleared is a fact the host reads from the executed plan, so the decision takes counts and a horizon-closed flag and never a transcript.
- A completion claim made by the same worker that did the work is the weakest evidence. A verifier that starts every criterion at failed, may flip one only with a recorded command and its output digest, and reports what the worker claimed but did not evidence, removes the self-report from the loop. A readiness verdict goes stale when an input changes, and only the criterion that depends on that input reopens.
- A second identical send-back to one finding shows that the instruction, not the worker, is missing something. The useful response is a rule that stops the finding recurring, so a repeated finding becomes a gap that settles only when a rule record is linked to it, and a third attempt is refused until it does.
- Every verdict is a stored decision with its evidence digests as premises, so an audit can ask who declared a run done and on what.

Decisions. Stall, review-due and completion are three served `Decide` question kinds because each is a choice among a closed set of answers from facts; none is a store. The loop engine keeps the gap, and no second counter of repeats exists. Plan-scoped credit accounting of R134.11 stays a record of one plan; the enforcing spend ledger is a capacity cell (MEDULLA-DURABLE-KERNEL-R867.1).

Residual owner rows. The harness applies the verdicts (MERISTEM-HARNESS-CYCLE-R103). The host supervises, asks and admits the stop (ARBORA-A2A-R027).
## Forecasting research (MEDULLA-DECISION-ENGINE-R910)

Question: does a pretrained time-series forecasting model help the engine, and what does the engine own if it does? Sources were read at their primary location on 2026-12-17. Nothing was downloaded and nothing was run.

### What the paper claims and does not claim

- The source is the paper "A decoder-only foundation model for time-series forecasting" (https://arxiv.org/abs/2310.10688, four versions, the last dated 2024-04-17).
- The model is a patched decoder with about 200M parameters, trained on about 100B time points. Pretraining data are search-interest series, page-view series, a synthetic set of 3M series and several public sets. The paper names M4, the hourly and 15 minute electricity sets, the hourly traffic set and the 10 minute weather set.
- The paper version is univariate and gives point forecasts only. Its training context is at most 512 steps. The input patch is 32 and the output patch is 128 steps.
- The zero-shot claim is accuracy close to supervised models trained on each dataset, on three held-out benchmark groups: a collection of 30 datasets, 8 seasonal series and four long-horizon sets. The paper states these were held out of pretraining.
- Contamination: the paper's own pretraining mix contains public benchmark sets (M4, electricity, traffic, weather). Later releases state larger and longer corpora. A public benchmark therefore says little about our series. It also cannot be audited for overlap by us. This is why acceptance uses only our own backtest.

### Versions and licences (code and weights are separate)

- `timesfm` repository: code is Apache-2.0. Weights of versions 1.0, 2.0 (500M parameters, 2048 context) and 2.5 (200M parameters, up to 16k context, optional 30M quantile head) are Apache-2.0. Weights of version 3.0 (about 330M parameters, 9 quantiles) are under a separate non-commercial licence: "restricted to non-commercial, non-production use". Source: https://github.com/google-research/timesfm.
- Consequence: the default model is never a 3.0 weight set. The record carries `licence_class` and the selection refuses a `non_commercial` or `unknown` class under commercial use (R910.5). Weights are fetched by pinned digest and never bundled.

### Open alternatives, compared as capabilities

- `chronos-forecasting` (Amazon): code Apache-2.0. The `chronos-bolt-base` weights page states Apache-2.0, about 205M parameters, CPU inference supported. Families range from 8M to 1.5B parameters. The newest family gives 103 quantile levels and supports multivariate and covariate input. Small sizes target CPU and edge hosts. The repository page names no separate weights licence, so each weight set is checked on its own page.
- `granite-tsfm` TinyTimeMixer (IBM): code Apache-2.0. The `granite-timeseries-ttm-r2` page states Apache-2.0 and about 0.8M to 1M parameters. It runs on CPU-only machines, with context 512 to 1536. This is the closest fit for a device-sized forecaster and for the small-case CPU rule.
- `uni2ts` Moirai (Salesforce): code Apache-2.0. The `moirai-1.1-R-base` weights page states `cc-by-nc-4.0`, so the weights are not usable commercially. The README adds a research-purpose notice. Rejected as a default.
- Local classical engines already in the engine: ARIMA, Holt-Winters and STL through `MineForecast` (`crates/medulla-mining/src/mining/forecast.rs`). They need no model file and are the baseline.
- The LSTM fitted per series in `data-science-mcp` (`data_science_mcp/training/deep_delegate.py::lstm_forecast`) is a per-series model with a Gaussian band from training residuals.

### Decisions

- D-F1. The engine stores, scores and chooses and runs no neural model. Reason: the engine has no neural runtime and the crate rules keep none; the connector already holds the optional torch extra. Rejected: a neural runtime in the engine, because it breaks the AVX2-free hosts and doubles the build.
- D-F2. A pretrained model is admitted per kind of series by its own backtest, with paired loss difference to both baselines. Reason: published results do not cover our data and may overlap the pretraining mix. Rejected: trusting the paper's tables.
- D-F3. Licence is a field of the record and a refusal of the choice. Reason: version 3.0 weights and the Moirai weights forbid commercial use. Rejected: a licence check in the connector only, because the choice is the engine's.
- D-F4. Seasonal naive is added to the engine's classical algorithms and is the fallback. Reason: it is the baseline every forecast competes with and the engine already holds the other classical engines. Rejected: a baseline in the connector only, because then the engine could not recompute the comparison.
- D-F5. Finance reaches decisions only through R103 and stays propose-only. Reason: the finance gate already refuses a probabilistic input as a kernel input (R902). Rejected: a finance forecast in sizing.
- D-F6. A capacity verdict does not read forecasts yet. Reason: R824 has a closed set of nine refusal codes mirrored in Python. A row follows when the first backtest on host disk series shows value. Rejected: changing the verdict now.
- D-F7. Boundary with the verified network design spec: that spec designs and proves a small network for one device. A forecaster built for a device becomes one more model entry with its own weights digest and goes through the same record, score and choice. That spec owns limits and proof. This spec owns the score and the choice.

### Consumers with existing data

- Host and disk capacity: the connector `systems-manager` serves `sm_disk_get_disk_usage` and `sm_disk_get_disk_space_report`. The connectors `fan-manager` and `grafana-mcp` serve temperature and metric reads (`fan_ingest_telemetry_temperature`, `grafana_query_prometheus`).
- Energy and cost: the connector `home-assistant-agent` serves `home_assistant_get_history` and `home_ingest_history`.
- Token and work load of agents: the connector `langfuse-agent` serves `langfuse_metrics_get`.
- Health measures: the connector `wger-agent` serves `wger_get_weight_entries` and `wger_get_measurements`.
- Inventory and sales: the connector `erpnext-agent` serves `erpnext_run_report`, which returns stock and sales reports. A daily series is built from a saved report, so the first run uses the series the engine ingests from it.
- Finance: only through R103 and the existing propose-only rows.
## Decision: independent proof checking and the proof shape (R652.15 to R652.19)

- D-91: The graph validates a proof requirement as data. The engine derives facts from the one evidence path (R652.15). A named SHACL component reads them (R652.16). An independent check is evidence of its own kind (R652.17) produced by a bounded worker process (R652.18). The standing predicate stays one function.

## Decision: comparison records and measured evolution (R707.7, R817.4 to R817.13)

- Grounding (read 2026-12-21): the ledger handler is `crates/medulla-handler-decide/src/decide/feature_ledger.rs`; the pair score is `score_pair` in `crates/medulla-decision-stats-records/src/decision/feature_match.rs`; the scheduled evaluation is `handle_decision_eval` in `crates/medulla-handler-decide/src/decide/jobs.rs`; revision reviews are `revision_review` in `crates/medulla-handler-decide-ladder/src/decide/stat_review.rs`.
- D-92: A comparison is a record of its own and not a ledger entry. Reason: it has many subjects, dated sources and successors. Rejected: findings as ledger notes, because a note cannot be compared with a later run.
- D-93: A vendor number never decides a standing. Reason: conditions differ and cannot be repeated. Rejected: a discount factor, because no fact sets its value.
- D-94: The licence rule is data with a fixed default of `blocked`. Reason: an unknown licence gives no right to copy. Rejected: a judgement at run time, because it cannot be repeated.
- D-95: Program optimisation stays in the engine (R810) and is one source of revision candidates. Rejected: a second optimizer in the harness.
- D-96: The bar for a change is the baseline measured now. Rejected: a stored best score, because it blocks sound changes after the workload moves. The same rule holds for the loop verdict (R653.10).
- D-97: A cause is ranked and never proven by observation alone. An ablation or a canary proves it. Rejected: a causal claim from the split of runs, because two changes can land together.
- D-98: A veto suppresses the same content and not the subject. Rejected: closing the subject, because later evidence may be right.
- D-99: An ontology draft without a core parent is refused at drafting. Rejected: admission first and mapping later, because unrooted classes cannot join.
