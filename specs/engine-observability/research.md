# MEDULLA-OBSERVE — Research

Governing spec: [spec.md](spec.md). Plan: [plan.md](plan.md).

Each entry states a decision, its rationale and the alternatives considered. All findings are in this platform's terms.

## Techniques

- **Progress witnesses.** A loop proves progress when a monotone value or a cursor changes between passes. A repeated witness is a livelock.
- **Heartbeat watchdogs.** A supervisor compares each job's last progress time with a deadline and flags the silent ones. The flag is a state, not a kill.
- **Structured transition events.** A state machine that logs each accepted and refused transition makes the past of a job readable after the fact.
- **Signal-based sampling.** A timer signal captures each thread's stack at a fixed rate. Folded stacks count identical stacks.
- **Build-id symbolization.** A stripped binary and its separate debug file share an identifier. A tool pairs a stack's offsets with the file of the same identifier.
- **Range seek on an ordered store.** An ordered key-value store resumes a scan from an exclusive key in logarithmic time, so a page costs the page, not the prefix.

## Decisions

### D-1. Owner: one new spec; two child-row extensions

- Decision: file the rows in `specs/engine-observability/`, ID `MEDULLA-OBSERVE`. Add `MEDULLA-CONTRACT-R060` for release symbols and `MEDULLA-DURABLE-KERNEL-R873` for the paging guard and seek cursor.
- Rationale: no row owns runtime introspection. Release symbols belong to the release owner. Lazy paging belongs to the durable kernel. Each extension is a new rollup with children, as the spec standard allows.
- Alternative considered: all rows in MEDULLA-OBSERVE. Rejected because it splits one capability across two owners.

### D-2. Runtime state is a dedicated admin read, not a graph query

- Decision: serve `Introspect` as one method with a closed section enum.
- Rationale: the data is process state that must answer when the graph store is the thing that is broken. A graph read needs the state lock that the incident held.
- Alternative considered: expose the registries as virtual graphs. Rejected because a stuck state lock blocks the diagnosis.

### D-3. A process-wide handle reaches deep crates

- Decision: `medulla_observe::global()` returns the registries. Tests build isolated instances through `Observe::new()`.
- Rationale: `page_in_remaining` lives in `medulla-persistence`. It cannot reach `ServerState`. A global read-mostly handle costs one `OnceLock` load.
- Alternative considered: thread a handle through `ServerState` and every spawn site. Rejected because it touches 150 call sites for no gain in safety.

### D-4. The sampler returns offsets, not only names

- Decision: each frame holds module, build-id and offset. Names are added when symbols exist.
- Rationale: the shipped binary is stripped. Offsets plus the symbol artifact of the same build-id resolve offline, with no gdb on the node.
- Alternative considered: ship unstripped binaries. Rejected because the server image grows past the package size limit.

### D-5. Seek replaces skip by an exclusive range

- Decision: resume with a range from the exclusive key `(graph, after)` to the exclusive successor of the graph scope `(graph + "\0", "")`.
- Rationale: the key components are `&str`. The smallest string above `graph` is `graph` followed by NUL, so no key of another graph can fall inside the range. The current comment calls this impossible; the bound closes the gap.
- Alternative considered: keep the skip scan and bound it. Rejected because the cost stays quadratic.

### D-6. The trace id sits outside the signed envelope

- Decision: `Request.trace_id` is optional and unsigned.
- Rationale: it carries correlation, not authority. Signing it changes the envelope format and breaks every client.
- Alternative considered: put it in the signed claims. Rejected because it forces a coordinated client release.

### D-7. Uncoded refusal text stays off the wire

- Decision: keep the rule, add a cause reference.
- Rationale: uncoded text may name request values. The reference lets an operator find the full text in the log without leaking it to the caller.
- Alternative considered: send the text. Rejected for the data-leak risk.

### D-8. The semantic stage worker is a background job (MEDULLA-OBSERVE-R003.4)

- Question: does an index build register as a task?
- Finding: R003.4 said the semantic stage work runs inside the request that completes a stage, so it is no background job. That held only for S6. The engine now also runs S1 to S5 in a started task (MEDULLA-FEDERATED-QUERY-R756).
- Decision: the worker registers as `semantic-stage-worker`, reports a cursor per completed lease, and shows claimed, completed and refused counts and lag in `Introspect`. Only S6 activation still runs inside the request that completes S5.
- Alternative refused: a second registry for index work. The task registry already carries the state machine, the cursor and the stall watchdog.

### D-9 to D-15. Decisions of the readiness pass

- D-9: Where the code and a row disagree on a fact, the row follows the code. This covers paths, lines, function names and the `INVALID_PARAMS` refusal of R002.2. A row never drops a specified rule this way.
- D-10: R006.4 keeps its rule that every production write of the state goes through `timed_write`. The direct write sites that remain are open delivery work of R006.4, not a change of the rule.
- D-11: R010.2 keeps its rule that a frame never holds a raw address alone and holds `file:line` when symbols exist. The unknown-module frame and the empty `file_line` field are open delivery work of R010.2.
- D-12: R003.5, R003.6 and R008.1 keep the `store-upgrade` task, the replica serve loop and the `catalog_recovery` step as specified behaviour. Each row now says that no code delivers that part yet.
- D-13: A rollup parent carries `Depends: none.`, because its children name their own prerequisites.
- D-14: R003.1 keeps its rule that a duplicate live name gets its own task id and stays listed. The name-keyed live list is open delivery work of R003.1.
- D-15: R004.4 keeps its budget of at most 256 bytes an event. The subject and trace id cuts are the delivered part of that bound.

## Grounding

- Refusal code: `crates/medulla-method-contract/src/contract/server_error_code.rs` declares `PARTIAL_MATERIALIZATION`; `:31` declares `NO_PROGRESS` (MEDULLA-OBSERVE-R001.1, MEDULLA-OBSERVE-R005.1).
- Uncoded refusal path: `crates/medulla-protocol-contracts/src/support_04.rs` (`Response::err`) adds the cause reference (MEDULLA-OBSERVE-R001.2).
- Trace context: `crates/medulla-protocol-types/src/protocol.rs:139` holds `Request.trace_id`; `crates/medulla-server-router/src/dispatch/request_boundary.rs:95` (`dispatch_with_context`) bounds it and opens the request span.
- Task registry: `crates/medulla-observe/src/registry/tasks.rs:167` (`TaskRegistry`), `crates/medulla-observe/src/lib.rs:35` (`global`), `crates/medulla-observe/src/spawn.rs:145` (`spawn`).
- Stall watchdog: `crates/medulla-observe/src/watchdog.rs:87` (`spawn_watchdog`) degrades a stalled `Materialization` task's graph (MEDULLA-OBSERVE-R005.3).
- Lazy paging: `crates/medulla-persistence-auxiliary-stores/src/cold_offload.rs` (`page_in_remaining`) reports the keyset cursor and reads the chaos hook at `:625`. Row MEDULLA-OBSERVE-R003.3 owns it.
- Introspection: `crates/medulla-handler-admin-schema/src/admin.rs:89` routes `Method::Introspect` to `crates/medulla-handler-admin-content/src/admin/introspect.rs` (`handle`).
- Scopes: `crates/medulla-capabilities/src/scopes.rs:243` declares `observe:profile` and `:244` declares `observe:read`, both class admin.
- Health deadline: `crates/medulla-server-router-arms/src/dispatch/router/service_control.rs:90` (`health_response`) bounds the state read by `observe.health_deadline_ms`.
- Build identity: `crates/medulla-version/src/build_info.rs:26` (`BUILD_INFO`); `crates/medulla-server/src/server_startup.rs:975` logs it.
- Profiling: `crates/medulla-observe/src/profile.rs:105` (`stacks`) and `:162` (`task_dump`).
- Knobs: `crates/medulla-server-request-context/src/knob_config.rs` (`KNOB_TABLE`); `:553` declares `observe.profile_max_seconds` as `Fixed`. Row MEDULLA-OBSERVE-R011 owns it.
- Cross-repo rows: `ARBORA-HOST-R008.1007` sends the trace id; `ARBORA-CAPACITY-R753` reads the `knobs` section.
<!-- frag:MEDULLA-OBSERVE-R007.5 -->
- The registry is `crates/medulla-observe/src/registry/warmups.rs:19` and the report hook is `crates/medulla-observe/src/report.rs:80` (row MEDULLA-OBSERVE-R007.5).
- The type is `crates/medulla-method-contract/src/readiness_report.rs:73` (row MEDULLA-OBSERVE-R007.5).
<!-- /frag:MEDULLA-OBSERVE-R007.5 -->
<!-- frag:MEDULLA-OBSERVE-R007.6 -->
- The report builder is `crates/medulla-observe/src/report.rs:27` and the blocker type is `crates/medulla-method-contract/src/readiness_report.rs:35` (row MEDULLA-OBSERVE-R007.6).
- The probe is `crates/medulla-server-obs/src/obs/http/mod.rs:371` (row MEDULLA-OBSERVE-R007.6).
<!-- /frag:MEDULLA-OBSERVE-R007.6 -->

## Assumptions

- A-1: Deep crates reach the registry without `ServerState`. Status: resolved-by-fact `crates/medulla-observe/src/lib.rs:35`. Decision: the process-wide handle of D-3.
- A-2: The runtime exposes only stable worker metrics to the engine. Status: resolved-by-fact `crates/medulla-observe/src/runtime_stats.rs:13`. Decision: R006.3 reports no local queue depth and no blocking-pool counts.
- A-3: The caller's trace id carries no authority. Status: decided D-6. Decision: the field stays outside the signed envelope.
- A-4: Two live jobs may share a task name. Status: decided D-14. Decision: each job gets its own task id and stays listed.
- A-5: The shipped server binary is stripped. Status: decided D-4. Decision: frames hold module, build-id and offset, and names only when symbols exist.

## Gap sweep

- crud: MEDULLA-OBSERVE-R003.1
- consumers: MEDULLA-OBSERVE-R006.6
- config: MEDULLA-OBSERVE-R011
- docs: MEDULLA-OBSERVE-R013
- observability: MEDULLA-OBSERVE-R002.1
- security-privacy: MEDULLA-OBSERVE-R006.5
- performance: MEDULLA-OBSERVE-R006.3
- deploy: MEDULLA-OBSERVE-R009.1
- non-goals: n/a: this spec adds no remote trace export and no automatic task kill. A stalled task is a state.

## Contradictions

- same-repo: C-1, C-2, C-3, C-4, C-5, C-6
- cross-repo-index: C-7
- constitution: none found; each row states its budgets (Article R-III) and R007.3 bounds the health read (Article R-II)
- ecosystem-boundaries: none found. Medulla owns the engine state, the wire and its Python client. Arbora only consumes the trace field and the knob read.
- C-1: R003.1 said a duplicate live name gets its own task id, but the live list is keyed by name (`crates/medulla-observe/src/registry/tasks.rs:228`). Resolution: decided D-14; the row keeps the rule and states the name key as open work.
- C-2: R002.2 said a bad trace id never refuses, but `dispatch_with_context` refuses an empty or over-long value with `INVALID_PARAMS` (`crates/medulla-server-router/src/dispatch/request_boundary.rs:102`). Resolution: decided D-9; the row and `contracts/trace-correlation.md` now name the refusal.
- C-3: R005.3 said a failed `Materialization` task degrades with `NO_PROGRESS`, but a failed page-in degrades with `PARTIAL_MATERIALIZATION` (`crates/medulla-persistence-auxiliary-stores/src/cold_offload.rs`). Resolution: decided D-9; the row now names both reasons.
- C-4: R006.4 says every production write of the state goes through `timed_write`, but direct writes remain, for example `crates/medulla-server/src/planner_promotion.rs:385`. Resolution: decided D-10.
- C-5: R010.2 says a frame never holds a raw address alone. A frame outside every module holds the raw address as its offset (`crates/medulla-observe/src/profile.rs:462`). Resolution: decided D-11.
- C-6: R003.5, R003.6 and R008.1 named a `store-upgrade` task, a registered replica loop and a `catalog_recovery` step that no code delivers. Resolution: decided D-12.
- C-7: R002.5 cited `ARBORA-HOST-R008.1007.1` and R006.12 cited `ARBORA-OPS-R753`; the index defines neither. Resolution: resolved `ARBORA-HOST-R008.1007` and `ARBORA-CAPACITY-R753` now stand in the rows, with `contracts/trace-correlation.md` and `contracts/knob-read.md`.

## Alternatives

- Expose the registries as virtual graphs. Rejected: a stuck state lock blocks the diagnosis (D-2).
- Thread an observe handle through `ServerState` and every spawn site. Rejected: it touches about 150 call sites for no gain in safety (D-3).
- Ship unstripped binaries. Rejected: the server image grows past the package size limit (D-4).
- Keep the skip scan in lazy paging and bound it. Rejected: the cost stays quadratic (D-5).
- Put the trace id in the signed claims. Rejected: it forces a coordinated client release (D-6).
- Send uncoded refusal text to the caller. Rejected: the text may name request values (D-7).
- A second registry for index work. Rejected: the task registry already carries the state machine, the cursor and the stall watchdog (D-8).
- Drop a duplicate live name from the task list. Rejected: a job missing from the list breaks the rule that every background job is visible (D-14).

## Review

- Author: spec-readiness author agent EO
- Reviewer: spec-readiness reviewer agent EO-R
- R-1: R003.1 had dropped its specified duplicate-name rule to match the code (C-1). Closed by: decided D-14
- R-2: R004.4 had dropped its 256-byte event budget. Closed by: decided D-15
- R-3: R012.1 and R012.2 named the faults `StallTask` and `SpinLoop` in the trigger, but the code names `stall_task` and `spin_guarded`. Closed by: MEDULLA-OBSERVE-R012.2
- R-4: A stray `Depends:` line split the requirements table after R006.12, and its test carried `(L1)` twice. Closed by: MEDULLA-OBSERVE-R006.12
- R-5: The trace contract tied the refusal vector to a parse test that does not cover it. Closed by: MEDULLA-OBSERVE-R002.2
- R-6: The `Code:` line of `spec.md` named a moved file and read as one 36-word sentence. Closed by: MEDULLA-OBSERVE-R007.2
- R-7: The analysis counted 60 rows and no shipped test; the spec holds 61 rows and 4 shipped tests. Closed by: MEDULLA-OBSERVE-R013
- R-8: Checked C-2, C-3, C-7, both contracts, the refusal codes, the cited lines, `Depends:` cycles and the cell count. No other fault found. Closed by: MEDULLA-OBSERVE-R006.12

## Storage faulted readiness (R007.6)

## Grounding

- Entry point: `control_response` at `crates/medulla-server-obs/src/obs/http/mod.rs:358`.
- Existing rows: `MEDULLA-OBSERVE-R004.2`, `MEDULLA-OBSERVE-R007.2`, `MEDULLA-DURABLE-KERNEL-R884.1`.

## Assumptions

- A-1: a blocker kind is additive on the wire. Status: resolved-by-fact `MEDULLA-OBSERVE-R007.2` carries a list of blockers.

## Gap sweep

- crud: n/a: a read
- consumers: the cluster probe and the monitoring rules
- config: n/a: no knob
- docs: n/a: generated
- observability: MEDULLA-OBSERVE-R007.6
- security-privacy: MEDULLA-OBSERVE-R007.6 (no payload)
- performance: MEDULLA-OBSERVE-R007.3
- deploy: n/a: engine code only
- non-goals: n/a: none

## Contradictions

- same-repo: none found.
- cross-repo-index: none found.
- constitution: none found.
- ecosystem-boundaries: none found.

## Alternatives

- A separate probe path. Rejected: `/readyz` already names blockers.

## Review

- Author: the native monitoring lane
- Reviewer: pending
