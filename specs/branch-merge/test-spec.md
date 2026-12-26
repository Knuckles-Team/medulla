# MEDULLA-BRANCH-MERGE test-spec

Proof levels follow the integration proof standard of `specs/decision-engine/test-spec.md`: L2 property and golden vector, L3 served Rust, L4 served client. A row's acceptance test enters through the production dispatch with a tenant and principal context. No delivery is claimed; every test below is planned.

## Positive

- `tests/test_branch_create.py::test_branch_create_and_refusals` (planned, L4). Branch creation round-trips the
  identity. Each refusal (empty name, duplicate, reserved namespace, foreign tenant, unresolvable
  base) returns a typed error. Each leaves no registry entry. *(MEDULLA-BRANCH-MERGE-R001)*
- `tests/test_branch_scoped_mutation.py::test_branch_write_invisible_until_merge` (L4). A write on a branch
  shows on that branch. It stays invisible on main and on sibling branches. It is idempotent
  under a tenant-scoped branch idempotency key. *(MEDULLA-BRANCH-MERGE-R002)*
- `crates/medulla-mutation-types/src/branch.rs::tests::branch_commit_appends_one_parent_and_round_trips` (L2). A plain
  branch commit appends exactly one parent, the prior head, and round-trips through serde.
  `refusal_set_and_default_branch_are_closed` proves the typed refusal set is closed and the
  default trunk name is reserved. *(MEDULLA-BRANCH-MERGE-R002.1)*
- `crates/medulla-server-served-tests/src/tests.rs::tests::test_served_branch_write_takes_no_envelope` (L3). An envelope, a batch of them
  and their drafts inside a branch write are refused, and nothing reaches the graph of the
  branch. *(MEDULLA-BRANCH-MERGE-R002.2)*
- `tests/test_branch_merge_base.py::test_merge_outcomes_up_to_date_and_fast_forward` (L4). Four fixture
  topologies (contained, descendant, diverged, disjoint) return the declared outcomes from the
  closed set. Fast-forward produces a single-parent receipt. Up-to-date publishes nothing.
  *(MEDULLA-BRANCH-MERGE-R003)*
- `tests/test_branch_three_way_merge.py::test_entity_level_outcomes` (planned). Disjoint, one-sided, and
  both-sides fixtures each produce the expected published target state. Unchanged entities adopt
  without row copy. *(MEDULLA-BRANCH-MERGE-R004)*
- `tests/test_branch_epistemic_conflict.py::test_evidence_weighted_resolution_and_open_conflict` (planned). Under
  a pinned epistemic policy, the winner selects per the policy. The resolved row keeps the
  contradiction link. It keeps both evidence refs. Without a policy, the conflict stays open with
  both candidates queryable. *(MEDULLA-BRANCH-MERGE-R005)*
- `crates/medulla-h-decide-served-stat-tests/src/decide/stat_tests/resolve_conflict_tests.rs::seeded_schema_pins_a_conflict_decision_in_a_fresh_tenant` (L3). A tenant with nothing published gets the `resolve_conflict.feature_schema` component from the engine seed, once and idempotently, and the conflict decision concludes under that pin. *(MEDULLA-BRANCH-MERGE-R005)*
- `tests/test_branch_time_travel.py::test_as_of_reads_and_diff`. As-of reads at three versions each
  equal that version's write set. The diff between versions equals the intervening commits.
  *(MEDULLA-BRANCH-MERGE-R006)*
- `tests/test_branch_merge_publish.py::test_atomic_two_parent_publication_and_replay`. The two-parent
  receipt reads back byte-identically. Replay against the same inputs returns the original
  receipt. *(MEDULLA-BRANCH-MERGE-R007)*
- `tests/test_branch_merge_publish.py::test_removed_property_is_removed_on_the_target` (planned, L4) and `::test_merge_into_main_applies_to_the_base_graph` (planned, L4). A property the source removed is removed on the target; a branch merges into the base graph, and a `main` that moved since the cut keeps its own version of each node both sides changed. *(MEDULLA-BRANCH-MERGE-R007)*
- `crates/medulla-server-router-arms/src/dispatch/router/branch_merge.rs::tests::crash_between_graph_batch_and_registry_commit_retries_to_one_commit` (planned, L3) and `crates/medulla-h-graph/src/graph_ops/branch/publish.rs::tests::unreplayable_payload_refuses_and_empty_principal_is_unknown` (planned, L2). A merge re-run after a crash between the graph batch and the registry commit writes one merge commit; an unreplayable payload refuses `BRANCH_PAYLOAD_UNREPLAYABLE` and an empty principal `MERGE_ACTOR_UNKNOWN`. *(MEDULLA-BRANCH-MERGE-R007)*

- `crates/medulla-compute-assemble/src/line_merge.rs::tests::clean_and_conflicting_hunks`. Disjoint hunks merge clean. Overlapping hunks and any binary overlap return `Conflict`. *(MEDULLA-BRANCH-MERGE-R008)*
- `tests/test_branch_landing_gate.py::test_failing_gate_blocks_merge_and_target_unchanged` (planned). A merge into a protected branch with one failing required gate refuses with `LANDING_GATE_BLOCKED` and leaves the target head unchanged. *(MEDULLA-BRANCH-MERGE-R009)*
- `tests/test_branch_line_merge.py::test_disjoint_hunks_merge_and_overlap_conflicts`. Two edits to disjoint lines merge. One shared line conflicts with `SOURCE_CONFLICT`. *(MEDULLA-BRANCH-MERGE-R010)*

## Failure modes

Each cell names the row that covers the failure, or says why it does not apply.

| Row | Invalid input | Missing dependency | Concurrency or race | Partial failure | Retry and idempotency | Timeout or limit | Authz boundary | Upgrade, migration, rollback |
|---|---|---|---|---|---|---|---|---|
| `MEDULLA-BRANCH-MERGE-R001` | MEDULLA-BRANCH-MERGE-R001 (a name outside the grammar refuses `BRANCH_NAME_INVALID`) | MEDULLA-BRANCH-MERGE-R001 (a base past the graph head refuses `BRANCH_BASE_UNKNOWN`) | MEDULLA-BRANCH-MERGE-R001 (a second create of one name refuses `BRANCH_EXISTS`) | MEDULLA-BRANCH-MERGE-R001 (every refusal precedes the registry write) | MEDULLA-BRANCH-MERGE-R001 (a repeated create refuses `BRANCH_EXISTS` and writes nothing) | n/a: a create writes one registry row and waits on nothing else | MEDULLA-BRANCH-MERGE-R001 (a foreign tenant refuses `BRANCH_TENANT_DENIED`) | n/a: the registry owner layout takes the typed upgrade refusal of the durable kernel |
| `MEDULLA-BRANCH-MERGE-R002.1` | MEDULLA-BRANCH-MERGE-R002.1 (the name grammar and the closed refusal set) | MEDULLA-BRANCH-MERGE-R002 (an unknown branch refuses before the batch compiles) | n/a: pure serde types with no shared state | n/a: pure types write nothing | MEDULLA-BRANCH-MERGE-R002 (the branch idempotency key returns the original commit) | n/a: pure types; a branch name holds at most 128 bytes | MEDULLA-BRANCH-MERGE-R002 (the tenant check of `resolve_target`) | MEDULLA-BRANCH-MERGE-R002.1 (`generation` decodes with a serde default) |
| `MEDULLA-BRANCH-MERGE-R002.2` | MEDULLA-BRANCH-MERGE-R002.2 (an envelope or a draft inside a branch write) | n/a: no outside service | n/a: judged for one request | n/a: judged before anything is written | n/a: refused before the key is claimed | n/a: one mutation | MEDULLA-BRANCH-MERGE-R002.2 (an envelope that names another person as its sender) | n/a: no stored format changes |
| `MEDULLA-BRANCH-MERGE-R003` | MEDULLA-BRANCH-MERGE-R003 (a pinned base that differs refuses `MERGE_TARGET_STALE`) | MEDULLA-BRANCH-MERGE-R003 (no common ancestor refuses `BRANCH_NO_COMMON_ANCESTOR`) | MEDULLA-BRANCH-MERGE-R007 (a moved target head refuses at apply) | MEDULLA-BRANCH-MERGE-R007 (a fast-forward publishes through one retry-safe plan) | MEDULLA-BRANCH-MERGE-R007 (the merge replay key returns the original receipt) | n/a: classification walks two loaded commit chains and waits on nothing | MEDULLA-BRANCH-MERGE-R003 (a foreign tenant refuses before any registry read) | MEDULLA-BRANCH-MERGE-R002.1 (`generation` decodes with a serde default) |
| `MEDULLA-BRANCH-MERGE-R004` | MEDULLA-BRANCH-MERGE-R004 (a claimed entity whose gate fails refuses `MERGE_ADOPTION_INVALID`) | MEDULLA-BRANCH-MERGE-R004 (a claimed entity with no recorded gate refuses) | n/a: a pure function over three pinned snapshots | MEDULLA-BRANCH-MERGE-R004 (one failure refuses the whole merge and publishes nothing) | n/a: a pure function returns the same plan for the same snapshots | n/a: a pure function with no input or output | MEDULLA-BRANCH-MERGE-R003 (the tenant check runs before the snapshots load) | n/a: a pure function stores nothing |
| `MEDULLA-BRANCH-MERGE-R005` | MEDULLA-BRANCH-MERGE-R005 (unparseable provenance leaves the record open with `CONFLICT_EVIDENCE_MISSING`) | MEDULLA-BRANCH-MERGE-R005 (no installed decider refuses `CONFLICT_DECIDER_MISSING`) | MEDULLA-BRANCH-MERGE-R007 (the publication owns the head check) | MEDULLA-BRANCH-MERGE-R005 (a seam failure refuses the whole merge) | MEDULLA-BRANCH-MERGE-R007 (the merge replay key returns the original receipt) | n/a: one decision per conflicting entity of one merge | MEDULLA-BRANCH-MERGE-R005 (each decision runs under the caller's verified context) | MEDULLA-BRANCH-MERGE-R003 (the receipt fields `conflicts` and `replayed` decode with serde defaults) |
| `MEDULLA-BRANCH-MERGE-R006` | MEDULLA-BRANCH-MERGE-R006 (a version off the chain or an inverted range refuses `BRANCH_VERSION_NOT_ON_CHAIN`) | MEDULLA-BRANCH-MERGE-R006 (an unknown or deleted branch refuses) | n/a: a read folds one loaded chain and writes nothing | n/a: a read writes nothing | n/a: a read has no side effect to repeat | MEDULLA-BRANCH-MERGE-R006 (knob `branch.diff_page_size` bounds each diff page) | MEDULLA-BRANCH-MERGE-R006 (the tenant check runs before any chain read) | n/a: a read stores nothing; an unknown payload method lists as `other` |
| `MEDULLA-BRANCH-MERGE-R007` | MEDULLA-BRANCH-MERGE-R007 (an empty principal refuses `MERGE_ACTOR_UNKNOWN`) | MEDULLA-BRANCH-MERGE-R005 (no installed decider refuses the whole merge) | MEDULLA-BRANCH-MERGE-R007 (a moved target head refuses `MERGE_TARGET_STALE`) | MEDULLA-BRANCH-MERGE-R007 (a crash between the graph batch and the registry commit retries to one commit) | MEDULLA-BRANCH-MERGE-R007 (the merge replay key returns the original receipt) | n/a: one graph batch and one registry transaction, with no wait loop | MEDULLA-BRANCH-MERGE-R007 (the graph batch runs under the caller's verified context) | MEDULLA-BRANCH-MERGE-R007 (an unreplayable payload method refuses `BRANCH_PAYLOAD_UNREPLAYABLE`) |
| `MEDULLA-BRANCH-MERGE-R008` | MEDULLA-BRANCH-MERGE-R008 (a binary blob never merges and conflicts) | n/a: a pure function over three byte slices | n/a: a pure function with no shared state | n/a: a pure function writes nothing | n/a: a deterministic function returns the same value | n/a: a pure function with no wait; the accept path bounds the blobs | n/a: a pure function; the accept path owns the caller check | n/a: a pure function stores nothing |
| `MEDULLA-BRANCH-MERGE-R009` | MEDULLA-BRANCH-MERGE-R009 (a verdict for another tree digest does not count) | MEDULLA-BRANCH-MERGE-R009 (a required gate with no passing verdict refuses `LANDING_GATE_BLOCKED`) | MEDULLA-BRANCH-MERGE-R007 (the publication owns the head check) | MEDULLA-BRANCH-MERGE-R009 (a refusal writes nothing and leaves the target head) | n/a: the check only reads, so a repeat gives the same answer | n/a: one tree read and one node read per required gate | MEDULLA-BRANCH-MERGE-R009 (the check reads only nodes the verified caller may see) | n/a: the check reads stored records and stores nothing |
| `MEDULLA-BRANCH-MERGE-R010` | MEDULLA-BRANCH-MERGE-R010 (a binary blob conflicts) | MEDULLA-BRANCH-MERGE-R010 (an unreadable blob refuses `MERGE_BLOB_UNREADABLE`) | n/a: a pure adapter with no shared state | MEDULLA-BRANCH-MERGE-R010 (every conflicting path lists in one `SOURCE_CONFLICT` and nothing lands) | n/a: a deterministic adapter returns the same bytes | n/a: a pure adapter with no wait | n/a: a pure adapter; the accept path owns the caller check | n/a: a pure adapter stores nothing |
| `MEDULLA-BRANCH-MERGE-R011.1` | n/a: malformed model content is refused by the toolchain pin before any theorem runs | n/a: the theorem has no row dependency; the merge rows it proves own their inputs | n/a: the merge is a pure function in the model | n/a: a failed theorem fails the run; nothing partial lands | n/a: the check is deterministic over the model content | n/a: the check budget is set by the formal-verification family's pin row | n/a: a CI and test surface with no tenant scope | MEDULLA-BRANCH-MERGE-R011.1 (an algebra-rule change stales the verdict through the content-hash binding) |
| `MEDULLA-BRANCH-MERGE-R011.2` | n/a: malformed model content is refused by the toolchain pin before any theorem runs | n/a: the theorem has no row dependency; the merge rows it proves own their inputs | n/a: the conflict detection is a pure function in the model | n/a: a failed theorem fails the run; nothing partial lands | n/a: the check is deterministic over the model content | n/a: the check budget is set by the formal-verification family's pin row | n/a: a CI and test surface with no tenant scope | MEDULLA-BRANCH-MERGE-R011.2 (a conflict-rule change stales the verdict through the content-hash binding) |
| `MEDULLA-BRANCH-MERGE-R012` | n/a: a write that does not decode is refused before the record is made. | MEDULLA-BRANCH-MERGE-R012 (a pair without a record is a conflict). | MEDULLA-BRANCH-MERGE-R012 (an edge that `main` writes while the merge waits is a conflict). | MEDULLA-BRANCH-MERGE-R012 (a merge with conflicts lands the other pairs whole). | MEDULLA-BRANCH-MERGE-R012 (a branch that landed merges again without a conflict of its own making). | n/a: one digest per pair and no wait of its own. | MEDULLA-BRANCH-MERGE-R012 (the receipt withholds rows the reader may not read, by the row rules of the engine identity spec). | MEDULLA-BRANCH-MERGE-R012 (the record outlives a restart between the write and the merge). |
| `MEDULLA-BRANCH-MERGE-R012.1` | n/a: a write that does not decode is refused before the record is made. | MEDULLA-BRANCH-MERGE-R012.1 (a pair without a version of its last change counts as unchanged). | MEDULLA-BRANCH-MERGE-R012.1 (a removal between the cut and the first write is a conflict). | MEDULLA-BRANCH-MERGE-R012.1 (the version is written in the commit that changes the edges). | MEDULLA-BRANCH-MERGE-R012.1 (a repeated removal gives one row). | MEDULLA-BRANCH-MERGE-R012.1 (a row ends when no open branch was cut before it). | n/a: the receipt withholds rows as R012 states. | MEDULLA-BRANCH-MERGE-R012.1 (a graph without rows of this kind is read as unchanged). |
| `MEDULLA-BRANCH-MERGE-R012.2` | n/a: the merge reads its own record. | MEDULLA-BRANCH-MERGE-R012.2 (a branch without a landed row is compared with its cut). | MEDULLA-BRANCH-MERGE-R012.2 (a node that main changed after the first merge is a conflict). | MEDULLA-BRANCH-MERGE-R012.2 (the record is written in the commit of the merge). | MEDULLA-BRANCH-MERGE-R012.2 (a repeated merge without a change writes nothing). | MEDULLA-BRANCH-MERGE-R012.2 (the record ends with the branch). | n/a: the receipt withholds rows as R012 states. | MEDULLA-BRANCH-MERGE-R012.2 (a branch of before has no record and is compared with its cut). |

## Negative

- Foreign-tenant branch creation and reads refuse before any state change.
- A mutation naming an unknown branch refuses. A deleted branch refuses. A foreign-tenant branch
  refuses. The graph stays unchanged.
- A merge with no common ancestor refuses with a typed error. It never invents an implicit base.
- An adopted entity that fails constraint or ABox validation refuses the whole merge. The refusal
  is atomic. No partial merge publishes.
- A missing epistemic policy refuses resolution. Stale evidence refs refuse. Nonfinite confidence
  refuses. The engine leaves the entity unmerged. It never guesses.
- An as-of read at a version not on the branch chain refuses. A cross-tenant diff refuses. Both
  return typed errors.
- A target that advanced past its recorded head refuses as stale. The merge never rebases
  silently. It never claims a rollback.

## Integration

- Full agent loop: create branch, write, diff, merge (fast-forward and three-way), read the merged
  state on main with provenance intact.
- Two concurrent branches write disjoint entities. The merge is clean. The same two branches
  write the same entity. The pinned policy produces a typed conflict.
- Merge publication under the cluster feature replicates through raft. A follower catches up. It
  serves the merged state.

## Quality and release proof

- Clippy, test, jscpd, CCCC, dupehound, KISS gates pass on the merge pass.
- The no-duplicate-authority check confirms the merge reuses the existing commit and validation
  authorities. It adds no parallel authority.
- Release proof follows MEDULLA-CONTRACT. Exact-head CI receipts record in this directory.

## Test bindings

Each row's acceptance test binds its ID where the test lands. The lines below record the planned homes. The spec-trailers gate resolves the spec PR's trailer.

- `# spec: MEDULLA-BRANCH-MERGE-R001` — `tests/test_branch_create.py::test_branch_create_and_refusals` (planned, L4)
- `# spec: MEDULLA-BRANCH-MERGE-R002` — `tests/test_branch_scoped_mutation.py::test_branch_write_invisible_until_merge` (L4)
- `# spec: MEDULLA-BRANCH-MERGE-R002.2` — `crates/medulla-server-served-tests/src/tests.rs::tests::test_served_branch_write_takes_no_envelope` (L3); `crates/medulla-server-graph-request-boundary/src/dispatch/request_boundary/preflight.rs::tests::a_write_inside_a_branch_meets_the_same_bounds` (L1)
- `# spec: MEDULLA-BRANCH-MERGE-R003` — `tests/test_branch_merge_base.py::test_merge_outcomes_up_to_date_and_fast_forward` (planned, L4)
- `# spec: MEDULLA-BRANCH-MERGE-R004` — `tests/test_branch_three_way_merge.py::test_entity_level_outcomes` (planned, L4); `crates/medulla-h-graph/src/graph_ops/branch/time_travel.rs::tests::entities_key_nodes_by_type_and_edges_by_pair` (planned, L2); `crates/medulla-h-graph/src/graph_ops/branch/publish.rs::tests::recorded_gate_completes_the_required_order_for_every_entity` (planned, L2)
- `# spec: MEDULLA-BRANCH-MERGE-R005` — `tests/test_branch_epistemic_conflict.py::test_evidence_weighted_resolution_and_open_conflict` (planned, L4); `crates/medulla-h-graph/tests/branch_merge.rs::conflict::candidates_come_from_provenance_and_missing_evidence_stays_open` (planned, L2); `crates/medulla-h-decide-served-stat-tests/src/decide/stat_tests/resolve_conflict_tests.rs::seeded_schema_pins_a_conflict_decision_in_a_fresh_tenant` (L3)
- `# spec: MEDULLA-BRANCH-MERGE-R006` — `tests/test_branch_time_travel.py::test_as_of_reads_and_diff` (L4)
- `# spec: MEDULLA-BRANCH-MERGE-R007` — `tests/test_branch_merge_publish.py::test_atomic_two_parent_publication_and_replay` (L4)
- `# spec: MEDULLA-BRANCH-MERGE-R007` — `tests/test_branch_merge_publish.py::test_fast_forward_target_reads_source_data` (planned, L4)
- `# spec: MEDULLA-BRANCH-MERGE-R007` — `tests/test_branch_merge_publish.py::test_removed_property_is_removed_on_the_target` (planned, L4); `tests/test_branch_merge_publish.py::test_merge_into_main_applies_to_the_base_graph` (planned, L4); `crates/medulla-server-router-arms/src/dispatch/router/branch_merge.rs::tests::crash_between_graph_batch_and_registry_commit_retries_to_one_commit` (planned, L3); `crates/medulla-h-graph/src/graph_ops/branch/publish.rs::tests::unreplayable_payload_refuses_and_empty_principal_is_unknown` (planned, L2)
- `# spec: MEDULLA-BRANCH-MERGE-R008` — `crates/medulla-compute-assemble/src/line_merge.rs::tests::clean_and_conflicting_hunks` (L2)
- `# spec: MEDULLA-BRANCH-MERGE-R009` — `tests/test_branch_landing_gate.py::test_failing_gate_blocks_merge_and_target_unchanged` (planned, L3)
- `# spec: MEDULLA-BRANCH-MERGE-R010` — `tests/test_branch_line_merge.py::test_disjoint_hunks_merge_and_overlap_conflicts` (planned, L4)

## Row test entries

- `MEDULLA-BRANCH-MERGE-R011.1`: `tests/formal/test_merge_laws.py::test_merge_laws_hold` (L2, planned; new: `tests/formal/test_merge_laws.py`) proves the Outcome.
  - Tests: `tests/formal/test_merge_laws.py::test_merge_laws_hold`
  - Fixture: `branch_merge_model`, the model file `formal/models/branch-merge.lean` under the pinned toolchain and library cache, plus a planted-violation copy.
  - Asserts: the check of `bm/merge_laws` reports no error and no open goal and the verdict is the same on two runs.
  - Negative: a model whose `merge` is left-biased (the planted law violation) fails `merge_laws` with FORMAL_CHECK_FAILED; a model that exceeds 900 s fails with FORMAL_CHECK_FAILED reason `timeout`.
- `MEDULLA-BRANCH-MERGE-R012`: `tests/identity/test_branch_edges_served.py::test_a_merge_keeps_every_edge_that_main_changed` (L4): `main` adds, changes, closes and removes an edge after the cut, both sides write the same, a node goes with its edges, and the engine restarts before the merge; `::test_a_branch_that_landed_goes_on_from_there` (L4); `::test_a_second_branch_sees_what_the_first_one_landed` (L4), `::test_a_branch_from_before_a_restart_does_not_write_over_a_changed_node` (L4); `crates/medulla-server-router/src/dispatch/dispatch_e2e_tests/planned.rs::a_merge_into_main_sees_the_edge_that_main_wrote_while_it_waited` (L3).
- `MEDULLA-BRANCH-MERGE-R012.1`: planned L4 `tests/identity/test_branch_edges_served.py::test_an_edge_removed_before_the_first_write_of_the_branch_is_a_conflict`.
- `MEDULLA-BRANCH-MERGE-R012.2`: planned L4 `tests/identity/test_branch_edges_served.py::test_a_landed_branch_that_changes_a_node_again_is_no_conflict`.
- `MEDULLA-BRANCH-MERGE-R011.2`: `tests/formal/test_conflict_completeness.py::test_every_conflict_is_reported` (L2, planned; new: `tests/formal/test_conflict_completeness.py`) proves the Outcome.
  - Tests: `tests/formal/test_conflict_completeness.py::test_every_conflict_is_reported`
  - Fixture: `branch_merge_model`, the model file `formal/models/branch-merge.lean`, plus two planted copies (a dropped pair and an extra pair).
  - Asserts: the check of `bm/conflict_completeness` reports no error and no open goal; both directions of the equivalence hold, so no conflict is dropped and no non-conflict is reported.
  - Negative: a model that drops one conflicting pair fails with FORMAL_CHECK_FAILED; a model that reports a non-conflicting pair fails with FORMAL_CHECK_FAILED.
