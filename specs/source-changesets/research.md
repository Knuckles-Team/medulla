# MEDULLA-SCM research

## 2026-12-05: gates, embeddings and releases inside the engine

### Question

What is still missing for the ecosystem to be developed inside the engine, with the source graph as the working system of record, gates run natively, and releases cut from it?

### Inputs

Two published redesigns of source control for very large monorepositories (2026) were read.

- **A changeset-log system.** It replaced git outright. A changeset lists only the files changed against its first parent, with content-addressed blob pointers. A ref update is one compare-and-swap. Blame, path history and the commit graph are derived data. Commits, rebases and merges run on the server; there is no push. Clients are always online, and the working copy is optional and sparse. Jobs read a diff against a merge base without a checkout. It runs tiered read caches with the same calls at every tier, and post-landing testing with automated bisect and revert in place of a global merge queue.
- **A git-compatible backend.** It kept the git protocol and client and rebuilt the server. Pushes stream into immutable packs in a blob store. Each ref is versioned in a metadata store with per-ref compare-and-swap and causal, not global, consistency. Fetch planning is logarithmic, packs are compacted in levels and reused across clients, and regional caches serve them.

### What this repository already has

The first design is close to this spec: the changeset log (R001 to R003), trees by query (R004), derived history and blame (R005), a live code graph (R006), path grants (R007), verdict records (R008), bisect and revert (R009), git import and export with identical ids (R010, R014), agent provenance (R012) and symbol edits (R013). `MEDULLA-SDLC-R012` already makes every ecosystem repository ingested, spec rows records, and changesets bound to rows. So the work here is the gaps, not a new system.

### Gaps and decisions

1. **The engine records verdicts but does not run gates.** Today a harness runs the hooks and posts verdicts. Decision: gates become engine tasks (R015). Their definitions are records (R015.1). Structural gates run over the graph as shapes or queries (R015.2), which is where an ontology-driven engine is stronger than a file-based one. Selection uses the reasoned dependency closure (R015.3). Verdicts are reused per gate input closure (R015.4). Admission honours declared worker capacity, cheap first (R015.5). One task registry and one state machine carry every background job (R015.6). Tool gates read only their input closure and run in the meristem sandbox (R015.7).
2. **Merge model.** The first design drops the global merge queue for post-landing tests plus bisect and revert. Decision: support both per branch (R015.8). `PreLand` stays the default for public repositories, because the public mirror keeps owner-only merges.
3. **Embeddings.** Freshness was implicit. Decision: re-embed only changed bodies, off the accept path, and expose `freshness: pending` rather than a stale vector (R006.1).
4. **Footprint.** Ingesting the whole ecosystem must not repeat the disk pressure that retired a build host. Decision: a bound derived from the laptop-size targets, checked before write (R006.2).
5. **Release.** Package index trusted publishing accepts identities from hosted CI providers only. Decision: a sandboxed build runs as a tool gate and the engine records its artifact (R016.1), tags through the mirror (R016.2), public CI publishes keylessly, and the two digests are compared (R016.3). The engine never holds an index token.
6. **Read tiers.** Both designs serve reads through tiered caches. Not specified yet: at the ecosystem's current size one engine serves the reads. Revisit when the read rate of agents measures above one engine's capacity.

### Dependencies and order

- Reasoner speed gates R015.2 and R015.3: the shape and closure work needs the reasoner's 1 s bound met on the ecosystem code graph first (tracked in the reasoner performance issue).
- The owner guard at the write chokepoint (`MEDULLA-IDENTITY-R760.4`) must land before agents edit code nodes at scale.
- Order: R006.1 and R006.2, then R015.1, .6, .5, .4, .3, .7, then R015.2 one gate at a time with its parity test, then R015.8 and .9, then R016.

### Rows to file in other repositories

- `PIPE`: the gate catalog record each repository adopts (gate id, kind, inputs, cost class), and the release rule that a publish reads engine verdicts for the tagged head.
- `ARBORA`: served gate operations (status of a changeset's gates, re-run, landing policy) over the door.
- `MERISTEM`: the sandbox that materializes a `Tool` gate's input closure, runs the tool with no network, and returns the verdict and any build artifacts.
- `SCION`: the client calls for gate status and verdict reads.

## Grounding

- Served entry: `crates/medulla-server-router/src/dispatch/router/graph_lifecycle.rs:198` routes `SubmitChangeset`; `:189` routes `SubmitSymbolEdit`.
- Changeset handler: `crates/medulla-server-router-boundary/src/dispatch/router/submit_changeset.rs` (`handle_submit_changeset`), rows MEDULLA-SCM-R002 and MEDULLA-SCM-R012.
- Accept path: `crates/medulla-handler-ingest-changeset/src/source_changeset.rs` (`verify_submission`), `:139` (`accept_blobs`), `:485` (`accept`), row MEDULLA-SCM-R001.
- Disjoint check: `crates/medulla-handler-ingest-changeset/src/source_changeset.rs` (`path_set_disjoint`) calls `crates/medulla-transaction-occ/src/occ.rs`, row MEDULLA-SCM-R003.1.
- Record types: `crates/medulla-source-types/src/source_changeset.rs:268` (`Changeset`), `:47` (`ChangesetRefusal`), `:165` (`Trailers::parse`).
- Tree query: `crates/medulla-compute-assemble/src/source_tree.rs:149` (`tree_at`) and `crates/medulla-handler-ingest-changeset/src/source_tree.rs` (`read_tree`), row MEDULLA-SCM-R004.
- History and blame: `crates/medulla-compute-assemble/src/source_history.rs:162` (`apply_changeset`), `:451` (`blame`), `crates/medulla-handler-ingest-changeset/src/source_history.rs` (`read_blame`).
- Write-grant check on submit: `crates/medulla-server-router-boundary/src/dispatch/router/submit_changeset.rs`, rows MEDULLA-SCM-R007 and MEDULLA-SCM-R013.4.
- Path grants: `crates/medulla-ingest-job-types/src/source_path_grant.rs` (`ListPathGrantsRequest`) and `crates/medulla-persistence-auxiliary-stores/src/branch_registry_store.rs` (`principal_path_grants`).
- Gate verdicts: `crates/medulla-handler-ingest-repository/src/gate_verdict.rs:43` (`record`) and `crates/medulla-source-types/src/gate_verdict.rs:60` (`LandingPolicy`).
- Git codec: `crates/medulla-handler-ingest-changeset/src/source_changeset/git.rs` (`export_pack_with_format`) and `:738` (`head_commit_id`), rows MEDULLA-SCM-R010 and MEDULLA-SCM-R851.
- Revert: `crates/medulla-handler-ingest-changeset/src/source_revert.rs` (`plan_revert`) and `:18` (`MAX_REVERT_WINDOW`), row MEDULLA-SCM-R009.1.
- Symbol edits: `crates/medulla-compute-assemble/src/source_symbol_edit.rs:145` (`project_symbol_edit`) and `crates/medulla-enrich/src/symbol_edit_verify.rs:109` (`verify_roundtrip`).
- Simulation harness: `tests/integration.rs:286` mounts `tests/simulation/source_changesets.rs`, row MEDULLA-SCM-R011.
- Task machine: `crates/medulla-observe/src/machine/task.rs:174` (`TaskState::apply`), row MEDULLA-SCM-R015.6.
- Draft diff and merge: `crates/medulla-compute-assemble/src/line_merge.rs:66` (`diff_chunks`) and `:111` (`merge_lines`), adapted by MEDULLA-BRANCH-MERGE-R010, back MEDULLA-SCM-R020.1 and MEDULLA-SCM-R020.2.
- Draft grants and run checks: `crates/medulla-ingest-job-types/src/source_path_grant.rs:82` (`resolve`) and `:91` (`allows`) back MEDULLA-SCM-R020.1; MEDULLA-SCM-R012 backs the run check.
- Draft tree overlay and impact: `crates/medulla-compute-assemble/src/source_tree.rs:149` (`tree_at`) backs MEDULLA-SCM-R020.5; MEDULLA-SCM-R015.3 and MEDULLA-SCM-R015.2 back MEDULLA-SCM-R020.3 and MEDULLA-SCM-R020.4.
- Draft write path: `crates/medulla-server-ops/src/api/ingest/graph.rs:15` (`commit_gateway`) stores the node; `crates/medulla-handler-ingest-changeset/src/source_changeset.rs:667` (`accept`) lands the changeset.
- Planned and absent: the draft rows MEDULLA-SCM-R020.1 to MEDULLA-SCM-R020.5 name files that do not exist yet. So do the gate rows MEDULLA-SCM-R015.1 to MEDULLA-SCM-R016.3, MEDULLA-SCM-R006.1 and MEDULLA-SCM-R006.2 name files that do not exist yet.

## Assumptions

- A-1: Every source method enters through one dispatch arm. Status: resolved-by-fact `crates/medulla-server-router/src/dispatch/router/graph_lifecycle.rs:189`. Decision: rows cite this arm, not a second route file.
- A-2: The path grants of `SetPathGrant` are the one authorization source for path reads. Status: resolved-by-fact `crates/medulla-persistence-auxiliary-stores/src/branch_registry_store.rs:709`. Decision: `ListPathGrants` decodes the same rows.
- A-3: The gate rows describe target behaviour that the code does not hold yet. Status: decided D-6. Decision: clauses state the row text, and status stays computed.
- A-4: A refusal code may appear in a row before the code emits it. Status: decided D-8. Decision: the planned codes stay in the rows that own them.
- A-5: A draft is mutable, so it cannot be a branch commit. Status: decided D-10. Decision: a draft is a graph node written through the mutation gateway.
- A-6: The line merge detects every stale hunk through overlapping line ranges. Status: resolved-by-fact `crates/medulla-compute-assemble/src/line_merge.rs:111`. Decision: no second staleness check exists.

## Gap sweep

- crud: MEDULLA-SCM-R007.1, MEDULLA-SCM-R020.1
- consumers: MEDULLA-SCM-R851, MEDULLA-SCM-R020
- config: MEDULLA-SCM-R004
- docs: n/a: the spec adds no public documentation page, and method docs come from the generated method list
- observability: MEDULLA-SCM-R015.6
- security-privacy: MEDULLA-SCM-R007.1
- performance: MEDULLA-SCM-R013.7, MEDULLA-SCM-R020.2
- deploy: n/a: the methods ship inside the engine binary, with no new service or deployment unit
- non-goals: n/a: tiered read caches stay out of scope until one engine cannot serve the agent read rate

## Contradictions

- same-repo: C-1 to C-10, C-12
- cross-repo-index: none found; `ARBORA-OPS-R848.4`, `ARBORA-OPS-R851`, `MERISTEM-SCM-R001`, `MERISTEM-SCM-R002` and `PIPE-GATES-R004` exist and match the seams in plan.md
- constitution: C-11
- ecosystem-boundaries: none found; the engine stores and decides, and the sandbox run stays with meristem (MEDULLA-SCM-R015.7)
- C-1: research.md cited `MEDULLA-IDENTITY-R760.6`, which is no row. The owner guard is `MEDULLA-IDENTITY-R760.4`. Resolution: resolved; the Dependencies list now cites `MEDULLA-IDENTITY-R760.4`.
- C-2: rows cited handler files under `medulla-server-router` and a route in `native_routes.rs`. The handlers live in `crates/medulla-server-router-arms/src/dispatch/router/`. Resolution: resolved; the row paths, method files and line numbers now match the code.
- C-3: MEDULLA-SCM-R013.5 says no code is declared twice. `crates/medulla-method-contract/src/contract/server_error_code.rs` declares the seven codes again. Resolution: decided D-1.
- C-4: MEDULLA-SCM-R013.4 says a refusal writes nothing. `prepare` stores blobs at `crates/medulla-handler-ingest-changeset/src/source_symbol_edit.rs`. The write-grant check runs later, at `crates/medulla-server-router-boundary/src/dispatch/router/submit_changeset.rs`. So `PATH_WRITE_DENIED` and accept refusals leave unreferenced blobs. The seven refusals of MEDULLA-SCM-R013.5 fire before that store and leave nothing. The chain and head stay unchanged, so no grant is bypassed. Resolution: decided D-2.
- C-5: MEDULLA-SCM-R013.3 names one parse entry at `crates/medulla-compute/src/parser/tree_sitter.rs:255`. The code calls a second entry through `parse_clean` (`crates/medulla-enrich/src/symbol_edit_verify.rs:55`). Resolution: decided D-3.
- C-6: MEDULLA-SCM-R014 bounds the export by `history_max_commits`, which the handler does not apply. It and MEDULLA-SCM-R851 also emit `GIT_EXPORT_TREE_READ_FAILED`, which the rows do not list. Resolution: decided D-4.
- C-7: MEDULLA-SCM-R010 reads configured knobs, but the handler uses default constants. MEDULLA-SCM-R001 says bytes arrive through `stream_blob_put`, while `accept_blobs` only reads. Resolution: decided D-4.
- C-8: MEDULLA-SCM-R007.1 refuses `ACCESS_DENIED`, but `crates/medulla-capabilities/src/error_routing.rs:1587` registers only `PATH_GRANT_INVALID`. MEDULLA-SCM-R009.1 also refuses `PATH_READ_DENIED` (`revert_changeset.rs:93`). Resolution: decided D-5.
- C-9: MEDULLA-SCM-R013.6 stores a refusal code as a verdict. A refused edit never lands, so the stored verdict is always `confirmed`. MEDULLA-SCM-R013.7 benches `prepare`, not the handler. Resolution: decided D-2.
- C-10: rows MEDULLA-SCM-R002, MEDULLA-SCM-R003, MEDULLA-SCM-R006, MEDULLA-SCM-R007 and MEDULLA-SCM-R009 hold their own behaviour and have children. They listed prerequisites, not children. Children MEDULLA-SCM-R006.1 and MEDULLA-SCM-R007.1 listed their parent. Resolution: decided D-7.
- C-11: constitution article R-III asks each row for a latency budget, a memory budget and a benchmark. Most leaf rows state none. Resolution: decided D-9.
- C-12: MEDULLA-SCM-R020.2 lands hunks that were proposed against an older base, while MEDULLA-SCM-R003 rebases whole path sets. Resolution: decided D-10.

## Decisions

- D-1: MEDULLA-SCM-R013.5 keeps one declaration per code. The delivering change removes the second declaration.
- D-2: MEDULLA-SCM-R013.4, MEDULLA-SCM-R013.6 and MEDULLA-SCM-R013.7 keep their targets. The clauses state the current code, and the gaps stay open work of those rows. The delivering change of MEDULLA-SCM-R013.4 checks write grants before `prepare` stores any blob.
- D-3: MEDULLA-SCM-R013.3 keeps the one parse entry it names. The delivering change routes the round trip through it.
- D-4: MEDULLA-SCM-R001, MEDULLA-SCM-R010, MEDULLA-SCM-R014 and MEDULLA-SCM-R851 keep their specified limits and knobs. The Refuses clauses name every code the code emits today.
- D-5: the Refuses clauses of MEDULLA-SCM-R007.1 and MEDULLA-SCM-R009.1 name the codes the handlers emit. The error-routing table gains the missing entries with those rows.
- D-6: the gate and build rows state target behaviour from the row text, because their code is planned.
- D-7: the standard counts every row with children as a rollup parent. A rollup parent lists its children, and a child never lists its parent. So MEDULLA-SCM-R002, MEDULLA-SCM-R003, MEDULLA-SCM-R006, MEDULLA-SCM-R007 and MEDULLA-SCM-R009 now list their children. Each child lists the parent prerequisites it needs. MEDULLA-SCM-R002.1 drops MEDULLA-SCM-R010, because the import lane runs after the trailers.
- D-8: planned codes such as `GATE_UNKNOWN` and `FOOTPRINT_BOUND_EXCEEDED` stay in their rows until the code adds them.
- D-9: four rows state budgets today. MEDULLA-SCM-R005.2 and MEDULLA-SCM-R013.7 state a latency and a memory budget. MEDULLA-SCM-R015.9 states a latency bound only. MEDULLA-SCM-R006.2 states a storage bound only. Only `benches/source_symbol_edit.rs` exists; the other three benches are planned. Every other leaf row lacks budgets, which is a gap against R-III. Each delivering change adds its row's budgets and bench at plan time.
- D-10: A draft is a graph node, accept reuses `merge_file` and `accept`, and a stale hunk lands nothing. The accept path of MEDULLA-SCM-R003 stays the one write path.
- D-11: `GetDraft` refreshes Stale hunks against the head, so no extra rebase method exists. The editor refreshes a stale hunk by reading the draft again.
- D-12: A draft is visible to its `author_principal` only. For an agent run that is the person who started the run.
- D-13: The engine wire of `contracts/ide-drafts.md` wins. Arbora and the connector follow it: `AcceptHunks` carries `message` and an idempotency key. A draft save sends blob digests, not content.

## Alternatives

- Rewrite rows to match the code. Rejected: a row keeps its target, and gaps stay visible as contradictions.
- Split each behaviour parent into a rollup and a new child row. Rejected: it renumbers rows that tests and seams already cite.
- A separate gate verdict store. Rejected: verdicts are sealed records of MEDULLA-SCM-R008, with no second store.
- Store a draft as a side branch of the commit chain. Rejected: a draft changes state, and the chain is append-only.
- Add a hunk applier and a second staleness check in the draft code. Rejected: the line merge of MEDULLA-BRANCH-MERGE-R008 already decides overlap.
- Let an agent write a changeset and ask for a revert. Rejected: a proposal would write source before a person reviews it.

## Review

- Author: spec-readiness author agent SC
- Reviewer: reviewer-medulla
- R-1: D-7 broke the rollup rule of the standard: five behaviour parents listed prerequisites, and two children listed their parent. Closed by: decided D-7
- R-2: MEDULLA-SCM-R002.1 depended on MEDULLA-SCM-R010, whose lane runs after the trailers. Closed by: MEDULLA-SCM-R002.1
- R-3: MEDULLA-SCM-R006.1 listed MEDULLA-INGEST-WORKER, a spec and no row. It now lists MEDULLA-INGEST-WORKER-R001 and the moved parent prerequisites. Closed by: MEDULLA-SCM-R006.1
- R-4: the Depends clause of MEDULLA-SCM-R013.3 held prose and the word and. Closed by: MEDULLA-SCM-R013.3
- R-5: MEDULLA-SCM-R006.2 extends the import planner of MEDULLA-SCM-R010 but did not list it. Closed by: MEDULLA-SCM-R006.2
- R-6: Depends IDs and Trigger, Outcome and Refuses clauses held code spans in many rows, for example MEDULLA-SCM-R012 and MEDULLA-SCM-R014. Closed by: MEDULLA-SCM-R012
- R-7: the clauses of MEDULLA-SCM-R015.8 described the merge check of MEDULLA-SCM-R008, not the landing mode. The row also lacked a default mode. Closed by: MEDULLA-SCM-R015.8
- R-8: the bound test of MEDULLA-SCM-R006.1 is absent but was not marked planned. The benches of MEDULLA-SCM-R006.2 and MEDULLA-SCM-R005.2 were also unmarked. Closed by: MEDULLA-SCM-R006.1
- R-9: the Shape sentences of MEDULLA-SCM-R015.1, MEDULLA-SCM-R015.6 and MEDULLA-SCM-R016.1 named absent types as present. Closed by: MEDULLA-SCM-R015.1
- R-10: the Outcome of MEDULLA-SCM-R006.1 held two outcomes. Closed by: MEDULLA-SCM-R006.1
- R-11: D-9 overstated the budgets and benches against constitution article R-III. Closed by: decided D-9
- R-12: C-4 holds in the code, and the failure-mode cell of MEDULLA-SCM-R013.4 hid it. Closed by: decided D-2
- R-13: sampled code truth of MEDULLA-SCM-R001, MEDULLA-SCM-R002, MEDULLA-SCM-R013.4, MEDULLA-SCM-R015.5, MEDULLA-SCM-R015.6 and MEDULLA-SCM-R015.8. The codes WORKER_UNKNOWN, TRANSITION_REFUSED and LANDING_GATE_BLOCKED exist. GATE_UNKNOWN, GATE_BUDGET_UNSATISFIABLE, BUILD_NOT_REPRODUCIBLE, RELEASE_GATES_UNMET and FOOTPRINT_BOUND_EXCEEDED are planned. The planned rows claim no current behaviour. Closed by: MEDULLA-SCM-R015.5
- R-14: No method listed the pending drafts of a principal, which `workspace.changeset.list` needs. Closed by: MEDULLA-SCM-R020.1
- R-15: The draft state Stale had no caller for `Rebased`, and the editor needs a refresh after `HUNK_STALE`. Closed by: decided D-11
- R-16: The draft machine had no event for discarding the last hunk, and `RestStale` and `AllHunksStale` had no owner. Closed by: MEDULLA-SCM-R020.1
- R-17: No row wrote the edges `holdsDraft` and `acceptedFrom`, and the `drafts` field of the workspace repeated them. Closed by: MEDULLA-SCM-R020.2
- R-18: `PreviewImpact` took a draft only, but arbora `workspace.tasks.run_affected` sends a draft or a diff. Closed by: MEDULLA-SCM-R020.3
- R-19: Visibility was tenant only, but arbora answers `DRAFT_NOT_FOUND` for another principal's draft. Closed by: decided D-12
- R-20: The grant check named "not the author", but the author is a person. It now names the agent identity. Closed by: MEDULLA-SCM-R020.2
- R-21: `draft_ttl_days` had no caller that expires a draft. Closed by: MEDULLA-SCM-R020.1
- R-22: Cross-repo: arbora R996.1 says accept calls `SubmitChangeset`, and its seam omits `SubmitDraft`, `GetDraft`, `ListDrafts`, `DiscardDraft`, `message` and the idempotency key. Arbora R996.8 never calls `RunDraftGates`. The connector seam `graph-rooted.md` sends content to `SubmitDraft`. Closed by: decided D-13
- R-23: Reconcile check of `ListDrafts`, `AcceptHunks`, `PreviewImpact` and `RunDraftGates` against the current `engine-changesets.md` and `ARBORA-OPS-R944.1` and `.8` of arbora: names and request shapes match. The arbora seam omits `PATH_READ_DENIED`, `REVISION_NOT_ON_CHAIN` and the `paths` form of `PreviewImpact`. Closed by: MEDULLA-SCM-R020.3. The arbora owner adds them to the seam.
- R-24: The code `CHANGESET_INVALID` is real (`ChangesetRefusal::ChangesetInvalid` in `crates/medulla-source-types/src/source_changeset.rs`). The draft rows did not state when it fires. Closed by: MEDULLA-SCM-R020.1. Rows R020.2 and R020.3 and the condition list in `contracts/ide-drafts.md`.
- R-25: A file entry was called the shape of `changed_paths`, but `ChangedPath` names its blobs `old_blob` and `new_blob`. Closed by: MEDULLA-SCM-R020.1.
- R-26: Rows cited moved crates (`medulla-server-router-arms`, `medulla-handler-ingest` served files, `source_path_grant.rs`, the lifecycle trace) and stale lines. Closed by: MEDULLA-SCM-R020.1, after the rebase onto the 3.3.6 line.
- R-27: Long sentences in the added rows. Closed by: MEDULLA-SCM-R020.1, with the wording pass over the changed files.
- R-28: Cross-repo: arbora text says `CHANGESET_INVALID` covers 'an empty or unknown `hunk_ids` list' only. Closed by: MEDULLA-SCM-R020.3. Arbora adds the full condition list of `contracts/ide-drafts.md`.
