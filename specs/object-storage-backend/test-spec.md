# MEDULLA-OBJECT-STORAGE-BACKEND test-spec

Proof levels follow the integration proof standard of `specs/decision-engine/test-spec.md`: L1 unit, L2 property and golden vector, L3 served Rust, L4 served client, L6 nightly. A test marked planned does not exist yet; no delivery is claimed.

## Positive

- `crates/medulla-storage-backend-spec/src/lib.rs::tests::both_variants_round_trip_over_the_wire` (the round trip) and `::refusals_are_typed_and_pure` (missing secret reference, unknown variant, unknown layout, each typed). Both backend
  variants round-trip. A missing secret reference refuses. An unknown variant refuses. An
  unknown layout refuses. Each refusal is typed. *(MEDULLA-OBJECT-STORAGE-BACKEND-R001)*
- `crates/medulla-storage-recovery/tests/object_reads.rs::versioned_reads_and_corruption_refusal`. Reads at three
  versions each equal that version's write set. A corrupted segment refuses with a typed error
  that names the version. Earlier versions stay readable. *(MEDULLA-OBJECT-STORAGE-BACKEND-R002)*
- `crates/medulla-persistence/src/object_store_backend/tests.rs::commit_before_ack_and_partial_publish`. A commit acks
  only after the manifest publish. An interrupted publish reopens the graph at the prior whole
  version. A concurrent CAS loss yields exactly one head.
  *(MEDULLA-OBJECT-STORAGE-BACKEND-R003)*
- `crates/medulla-persistence/src/object_store_backend/tests.rs::two_nodes_read_identical_state`. Two
  backends over one root read identical state, and a commit by either is read by the other.
  *(MEDULLA-OBJECT-STORAGE-BACKEND-R004)*
- `tests/test_object_storage_shared_root.py::test_multi_node_cold_open_and_rejoin`. Two engines open the
  same root and serve identical state. An engine that drops its local state rejoins and serves
  the newer state. *(MEDULLA-OBJECT-STORAGE-BACKEND-R004.1)*
- `tests/test_comparative_cost_gate.py::test_regression_guard_and_claim_eligibility`. The stamped
  JSONL records all four dimensions for a clean run. An injected fixed-cost regression fails the
  release guard. *(MEDULLA-OBJECT-STORAGE-BACKEND-R005)*

- `crates/medulla-storage-recovery/tests/object_archive.rs::overlap_refuses_and_adjacent_range_succeeds` and `::altered_segment_refuses_digest_mismatch`. An overlapping range refuses with `ARCHIVE_RANGE_OVERLAP`. A digest mismatch refuses with `ARCHIVE_DIGEST_MISMATCH`. *(MEDULLA-OBJECT-STORAGE-BACKEND-R006)*
- `tests/test_graph_copy_served.py::test_digest_mismatch_leaves_destination_empty`. A corrupted batch refuses and leaves the destination empty; a clean copy reads from the root. *(MEDULLA-OBJECT-STORAGE-BACKEND-R003.2)*
- `tests/test_object_storage_reads.py::test_cold_open_from_root`. A second engine with an empty local directory on the same root reads all 100 nodes. `::test_corrupt_segment_refuses_open`: a corrupted segment stops the open with `OBJECT_SEGMENT_DIGEST_MISMATCH`. *(MEDULLA-OBJECT-STORAGE-BACKEND-R002.1)*
- `crates/medulla-persistence/src/object_store_backend/tests.rs::client_resolves_secret_refs_from_the_lookup`. Secret references resolve through a lookup of named variables; an unset variable, a plain-http non-loopback endpoint and an outside-database scheme each refuse by name before any request. *(MEDULLA-OBJECT-STORAGE-BACKEND-R002.2)*
- `tests/test_loopback_object_store.py::test_conditional_puts_and_listing` and `src/operator_command.rs::tests::layouts_verb_prints_every_pinned_digest`. The loopback store honours create-only and ETag-matched puts and prefix listing; the layouts verb prints every pinned digest. *(MEDULLA-OBJECT-STORAGE-BACKEND-R002.3)*
- `tests/test_object_storage_commits.py::test_ack_follows_head_update`. A kill between segment upload and `HEAD` update keeps acked writes and drops the unacked write. *(MEDULLA-OBJECT-STORAGE-BACKEND-R003.1)*

## Negative

- An object-store spec without a declared durability class refuses at open.
- A manifest that names a missing segment refuses the read with a typed error. The graph's
  earlier versions stay readable.
- The engine never acks a client before the manifest publish is durable.
- A node without a placement grant for the tenant refuses before reads.
- A local cache behind a newer manifest replays the missing entries before it serves.
- A local cache ahead of `HEAD` refuses the open with `OBJECT_LOCAL_AHEAD`. It is never purged.
- A comparative run missing its environment stamp is claim-ineligible. A run missing its pinned
  revision is claim-ineligible. Neither enters the gate's evidence.

## Integration

- Full lifecycle on object storage: open, write, read at the prior version, second node reopens,
  commit from the second node, both nodes read the new version.
- Crash injection lands between segment write and manifest publish. The engine restarts. State
  equals the prior version exactly.
- Two nodes race the CAS on the same version publish. Exactly one publisher wins. The loser
  refuses as stale. It reconciles without a second head.

## Quality and release proof

- Clippy, test, jscpd, CCCC, dupehound, KISS gates pass on the new binding and harness.
- The no-duplicate-authority check confirms the object-store binding shares the store-authority
  chokepoint.
- Release proof follows MEDULLA-CONTRACT. Exact-head CI receipts record in this directory.

## Test bindings

Each row's acceptance test binds its ID where the test lands. The lines below record the homes. The spec-trailers gate resolves the spec PR's trailer.

- `# spec: MEDULLA-OBJECT-STORAGE-BACKEND-R001` — `crates/medulla-storage-backend-spec/src/lib.rs::tests::both_variants_round_trip_over_the_wire` and `::refusals_are_typed_and_pure` (existing, L1); `tests/test_object_storage_backend_spec.py::test_backend_spec_roundtrip_and_refusals` (planned, L4)
- `# spec: MEDULLA-OBJECT-STORAGE-BACKEND-R002` — `crates/medulla-storage-recovery/tests/object_reads.rs::versioned_reads_and_corruption_refusal` (planned, L2)
- `# spec: MEDULLA-OBJECT-STORAGE-BACKEND-R002` — `crates/medulla-store-apply-development-lane-tests/src/restore_round_trip_tests.rs::a_restore_round_trip_carries_every_graph_scoped_table` (L2)
- `# spec: MEDULLA-OBJECT-STORAGE-BACKEND-R002.1` — `tests/test_object_storage_reads.py::test_cold_open_from_root` and `::test_corrupt_segment_refuses_open` (planned, L4)
- `# spec: MEDULLA-OBJECT-STORAGE-BACKEND-R002.2` — `crates/medulla-persistence/src/object_store_backend/tests.rs::client_resolves_secret_refs_from_the_lookup` (existing, L1)
- `# spec: MEDULLA-OBJECT-STORAGE-BACKEND-R002.3` — `tests/test_loopback_object_store.py::test_conditional_puts_and_listing` (existing, L1); `src/operator_command.rs::tests::layouts_verb_prints_every_pinned_digest` (existing, L1)
- `# spec: MEDULLA-OBJECT-STORAGE-BACKEND-R002.4` — `crates/medulla-persistence/src/object_store_backend/tests.rs::open_from_setting_refuses_before_the_listener` (planned, L1)
- `# spec: MEDULLA-OBJECT-STORAGE-BACKEND-R002.5` — `crates/medulla-persistence/tests/object_store_restore.rs::restore_materializes_head_into_an_empty_local_store` (planned, L3)
- `# spec: MEDULLA-OBJECT-STORAGE-BACKEND-R003` — `crates/medulla-persistence/src/object_store_backend/tests.rs::commit_before_ack_and_partial_publish` (planned, L3)
- `# spec: MEDULLA-OBJECT-STORAGE-BACKEND-R003.1` — `tests/test_object_storage_commits.py::test_ack_follows_head_update` (planned, L4)
- `# spec: MEDULLA-OBJECT-STORAGE-BACKEND-R003.2` — `tests/test_graph_copy_served.py::test_digest_mismatch_leaves_destination_empty` (planned, L4); `benches/graph_copy.rs` (planned, L6)
- `# spec: MEDULLA-OBJECT-STORAGE-BACKEND-R003.3` — `crates/medulla-persistence/src/object_store_backend/tests.rs::first_commit_bootstraps_head_and_later_commits_publish` (planned, L3)
- `# spec: MEDULLA-OBJECT-STORAGE-BACKEND-R004` — `crates/medulla-persistence/src/object_store_backend/tests.rs::two_nodes_read_identical_state` (L3)
- `# spec: MEDULLA-OBJECT-STORAGE-BACKEND-R004.1` — `tests/test_object_storage_shared_root.py::test_multi_node_cold_open_and_rejoin` (planned, L4)
- `# spec: MEDULLA-OBJECT-STORAGE-BACKEND-R005` — `tests/test_comparative_cost_gate.py::test_regression_guard_and_claim_eligibility` (planned, L4)
- `# spec: MEDULLA-OBJECT-STORAGE-BACKEND-R006` — `crates/medulla-storage-recovery/tests/object_archive.rs::overlap_refuses_and_adjacent_range_succeeds` (planned, L2)

## Failure modes

Each cell names the covering row of this spec, or the reason the failure cannot occur.

| Row | Invalid input | Missing dependency | Concurrency or race | Partial failure | Retry and idempotency | Timeout or limit | Authz boundary | Upgrade, migration, rollback |
|---|---|---|---|---|---|---|---|---|
| `MEDULLA-OBJECT-STORAGE-BACKEND-R001` | MEDULLA-OBJECT-STORAGE-BACKEND-R001 (an unknown variant or unbound spec refuses typed). | MEDULLA-OBJECT-STORAGE-BACKEND-R002.2 (an unset secret variable refuses at client build). | n/a: `validate` and `admit` are pure functions over one value. | n/a: a refusal writes nothing and leaves the spec unchanged. | n/a: admission is pure and repeats with the same verdict. | n/a: admission reads no file or network and holds no wait. | n/a: the engine reads the operator setting at open, before any caller connects. | MEDULLA-OBJECT-STORAGE-BACKEND-R001 (a layout digest outside the lineage registry refuses). |
| `MEDULLA-OBJECT-STORAGE-BACKEND-R002.1` | MEDULLA-OBJECT-STORAGE-BACKEND-R002.1 (a corrupt segment refuses the open). | MEDULLA-OBJECT-STORAGE-BACKEND-R002.4 (the server opens only through the backend factory). | n/a: the test runs engine A and engine B one after the other. | MEDULLA-OBJECT-STORAGE-BACKEND-R003.1 (a kill before the `HEAD` update keeps the prior version). | MEDULLA-OBJECT-STORAGE-BACKEND-R002.5 (an entry the local store holds replays as a no-op). | n/a: the harness bounds each engine start with `wait_for_server`. | n/a: the test serves the deployment tenant and makes no placement call. | n/a: one build writes and reads the root in the test. |
| `MEDULLA-OBJECT-STORAGE-BACKEND-R002.2` | MEDULLA-OBJECT-STORAGE-BACKEND-R002.2 (a plain-http endpoint off loopback refuses). | MEDULLA-OBJECT-STORAGE-BACKEND-R002.2 (an unset secret variable refuses by field name). | n/a: resolution reads named variables and builds one client with no shared state. | n/a: every refusal happens before any request to the store. | n/a: resolution gives the same result for the same environment. | n/a: resolution sends no request to the store. | n/a: the store checks the credentials that the client builder reads. | n/a: resolution stores no data, so no migration applies. |
| `MEDULLA-OBJECT-STORAGE-BACKEND-R002.3` | n/a: the test fixture accepts any request on loopback. | n/a: the fixture uses only the Python standard library. | MEDULLA-OBJECT-STORAGE-BACKEND-R003 (conditional puts answer 412 to the losing writer). | n/a: the fixture keeps objects in memory and drops them on stop. | n/a: each fixture instance has function scope and starts empty. | n/a: the fixture binds port 0 on loopback for one test. | n/a: the fixture binds only to loopback and accepts any signature. | n/a: the fixture persists nothing between tests. |
| `MEDULLA-OBJECT-STORAGE-BACKEND-R002.4` | MEDULLA-OBJECT-STORAGE-BACKEND-R002.4 (an unreadable setting refuses `STORAGE_BACKEND_UNKNOWN`). | MEDULLA-OBJECT-STORAGE-BACKEND-R002.2 (an unresolved secret refuses before the listener opens). | n/a: startup reads the setting once before the listener opens. | MEDULLA-OBJECT-STORAGE-BACKEND-R002.5 (a failed restore exits startup with status 1). | n/a: a refused start exits, and the operator restarts with a fixed setting. | n/a: each object-store request runs under the client default timeout, per D-4. | n/a: startup reads the operator setting before the listener opens, so no caller exists. | MEDULLA-OBJECT-STORAGE-BACKEND-R001 (an unset or `local` setting keeps the redb default). |
| `MEDULLA-OBJECT-STORAGE-BACKEND-R002.5` | MEDULLA-OBJECT-STORAGE-BACKEND-R002.5 (a corrupt segment refuses `OBJECT_SEGMENT_DIGEST_MISMATCH`). | MEDULLA-OBJECT-STORAGE-BACKEND-R002.5 (a missing seal key refuses before any write). | n/a: the restore runs once at startup before the listener opens. | MEDULLA-OBJECT-STORAGE-BACKEND-R002.5 (the version install and the receipt share one transaction). | MEDULLA-OBJECT-STORAGE-BACKEND-R002.5 (an entry the local store holds replays as a no-op). | n/a: each object-store request runs under the client default timeout, per D-4. | n/a: the restore runs at startup before the listener opens, so no caller exists. | MEDULLA-OBJECT-STORAGE-BACKEND-R002.5 (a local copy ahead of `HEAD` refuses and stays). |
| `MEDULLA-OBJECT-STORAGE-BACKEND-R003.1` | n/a: the test sends fixed writes through the served client. | MEDULLA-OBJECT-STORAGE-BACKEND-R002.3 (the loopback store provides the hold and kill hooks). | MEDULLA-OBJECT-STORAGE-BACKEND-R003 (two racing publishers yield one head). | MEDULLA-OBJECT-STORAGE-BACKEND-R003.1 (a kill before the `HEAD` update keeps only acked writes). | MEDULLA-OBJECT-STORAGE-BACKEND-R002.5 (the restart replays held entries as no-ops). | n/a: the harness bounds each engine start with `wait_for_server`. | n/a: the test serves the deployment tenant and makes no placement call. | n/a: one build writes and reads the root in the test. |
| `MEDULLA-OBJECT-STORAGE-BACKEND-R003.2` | MEDULLA-OBJECT-STORAGE-BACKEND-R003.2 (a non-empty destination refuses before any write). | MEDULLA-OBJECT-STORAGE-BACKEND-R003.2 (a source read failure refuses `GRAPH_COPY_FAILED`). | n/a: the command refuses while an engine holds the data directory. | MEDULLA-OBJECT-STORAGE-BACKEND-R003.2 (a digest mismatch leaves the destination empty). | n/a: a refused copy leaves the destination empty, so the operator reruns the command. | MEDULLA-OBJECT-STORAGE-BACKEND-R003.2 (pages of 1,000 rows keep memory under 128 MiB). | n/a: an offline operator command on a local directory serves no caller. | MEDULLA-OBJECT-STORAGE-BACKEND-R003.2 (the copy writes the page form that the restore reads). |
| `MEDULLA-OBJECT-STORAGE-BACKEND-R003.3` | MEDULLA-OBJECT-STORAGE-BACKEND-R003.3 (a graph without a catalog row refuses `OBJECT_GRAPH_IDENTITY_MISSING`). | MEDULLA-OBJECT-STORAGE-BACKEND-R002.4 (without an attached store the commit stays local). | MEDULLA-OBJECT-STORAGE-BACKEND-R003 (the conditional `HEAD` put fences racing publishers). | MEDULLA-OBJECT-STORAGE-BACKEND-R003.3 (a publish error rolls the local write back before the ack). | MEDULLA-OBJECT-STORAGE-BACKEND-R002.5 (a replayed entry the local store holds is a no-op). | n/a: each publish request uses the default timeout of the object-store client. | n/a: the dispatch chokepoint authorizes the caller before the commit reaches the shard. | MEDULLA-OBJECT-STORAGE-BACKEND-R003.3 (the first commit bootstraps a version-zero snapshot). |
| `MEDULLA-OBJECT-STORAGE-BACKEND-R004.1` | n/a: the test sends fixed writes through the served client. | MEDULLA-OBJECT-STORAGE-BACKEND-R002.3 (the loopback fixture starts both engines). | MEDULLA-OBJECT-STORAGE-BACKEND-R003 (the conditional `HEAD` put fences two publishers). | MEDULLA-OBJECT-STORAGE-BACKEND-R002.5 (a rejoin restores from an empty directory). | MEDULLA-OBJECT-STORAGE-BACKEND-R002.5 (the restore replays held entries as no-ops). | n/a: the harness bounds each engine start with `wait_for_server`. | MEDULLA-OBJECT-STORAGE-BACKEND-R004 (the placement route refusal has its own proof). | n/a: both engines run the same build. |
| `MEDULLA-OBJECT-STORAGE-BACKEND-R005` | MEDULLA-OBJECT-STORAGE-BACKEND-R005 (an unstamped run is claim-ineligible). | MEDULLA-OBJECT-STORAGE-BACKEND-R005 (an unpinned run is claim-ineligible). | n/a: the gate reads one records file in one process. | n/a: the gate only reads records and writes no state. | n/a: the gate compares the same files to the same verdict. | MEDULLA-OBJECT-STORAGE-BACKEND-R005 (more than 10 percent growth of open actions fails). | n/a: a nightly job reads local files and serves no caller. | MEDULLA-OBJECT-STORAGE-BACKEND-R005 (the baseline is the previous release record). |
| `MEDULLA-OBJECT-STORAGE-BACKEND-R006` | MEDULLA-OBJECT-STORAGE-BACKEND-R006 (an overlapping range refuses `ARCHIVE_RANGE_OVERLAP`). | MEDULLA-OBJECT-STORAGE-BACKEND-R006 (an absent range refuses `ARCHIVE_MISSING`). | n/a: one archiver task per engine writes a scope serially, and D-5 keeps one engine per archive root. | MEDULLA-OBJECT-STORAGE-BACKEND-R006 (the manifest entry follows a read-back with a matching digest). | n/a: a segment object is immutable, and a repeated put of one range refuses as overlap. | n/a: each request uses the default timeout of the object-store client. | n/a: the archiver runs inside the engine and serves no caller. | MEDULLA-OBJECT-STORAGE-BACKEND-R006 (expiry rewrites the manifest before it deletes objects). |
| `MEDULLA-OBJECT-STORAGE-BACKEND-R007` | MEDULLA-OBJECT-STORAGE-BACKEND-R007 (an event outside the edges refuses) | MEDULLA-OBJECT-STORAGE-BACKEND-R007 (without an attached object store the tier stays warm) | MEDULLA-OBJECT-STORAGE-BACKEND-R007 (the per-graph tier lock orders a write against a promotion) | MEDULLA-OBJECT-STORAGE-BACKEND-R007 (a crash at any edge reopens readable with no byte lost) | MEDULLA-OBJECT-STORAGE-BACKEND-R007 (a repeated export finds the verified root) | MEDULLA-OBJECT-STORAGE-BACKEND-R007 (an export over 600 s or a promotion over 30 s ends) | MEDULLA-OBJECT-STORAGE-BACKEND-R007 (the root is keyed by tenant graph and incarnation) | MEDULLA-OBJECT-STORAGE-BACKEND-R007 (an absent tier byte reads as hot or warm) |
| `MEDULLA-OBJECT-STORAGE-BACKEND-R008` | n/a: the row adds no new input beyond three knobs with registry bounds | n/a: without an attached store the counters stay at zero | MEDULLA-OBJECT-STORAGE-BACKEND-R008 (relaxed atomic counters and a snapshot sweep) | MEDULLA-OBJECT-STORAGE-BACKEND-R008 (a crash loses at most one 15 s sweep) | MEDULLA-OBJECT-STORAGE-BACKEND-R008 (counters only increase) | MEDULLA-OBJECT-STORAGE-BACKEND-R008 (tenants beyond 4,096 fold into the overflow row) | MEDULLA-OBJECT-STORAGE-BACKEND-R008 (a tenant principal reads only its own row) | MEDULLA-OBJECT-STORAGE-BACKEND-R008 (a new table and optional fields; absent rows read as zero) |
| `MEDULLA-OBJECT-STORAGE-BACKEND-R009` | MEDULLA-OBJECT-STORAGE-BACKEND-R009 (a setting that is no valid store refuses the start) | MEDULLA-OBJECT-STORAGE-BACKEND-R009 (a store that does not answer refuses the start) | MEDULLA-OBJECT-STORAGE-BACKEND-R009 (two servers on one root follow MEDULLA-OBJECT-STORAGE-BACKEND-R004) | MEDULLA-OBJECT-STORAGE-BACKEND-R009 (a write whose upload fails is not acknowledged) | MEDULLA-OBJECT-STORAGE-BACKEND-R009 (a repeated upload of the same content is one object) | MEDULLA-OBJECT-STORAGE-BACKEND-R009 (a slow store ends the call at its deadline) | MEDULLA-OBJECT-STORAGE-BACKEND-R009 (the store is named by a secret reference that no answer shows) | MEDULLA-OBJECT-STORAGE-BACKEND-R009 (a server without the setting reads its local store as before) |

## Row test entries

- `MEDULLA-OBJECT-STORAGE-BACKEND-R007`:
  - Tests: new: `crates/medulla-persistence/src/graph_tier.rs::tests::crash_at_each_tier_edge_recovers` (L2) and new: `benches/cold_tier_scale.rs::cold_tier_receipt` (L5 bench). (planned)
  - Fixture: a seeded graph of 10,000 nodes and 50,000 edges (about 8 MiB); an object store in two forms, local-filesystem emulation and the same with 30 ms injected per request; 10^5 catalog-only cold graphs plus 1,000 active graphs; 200 seeded kill points across the six edges; a 24-core x86 host.
  - Asserts: first touch p95 <= 150 ms (local) and <= 400 ms with <= 6 requests (30 ms); a cold graph reports 0 resident bytes and 0 local bytes; object bytes <= 1.1 x logical; active read p99 with 10^5 cold graphs <= 2 x the p99 without; after each of 200 kills the graph reads equal to its pre-kill contents; a write to a cold graph appears after promotion exactly once; every event outside the eight edges returns `Illegal`.
  - Negative: `next_tier(Hot, ExportDone)` refuses `TIER_TRANSITION_ILLEGAL`; a promotion with a corrupted segment refuses `TIER_PROMOTE_FAILED` and the graph stays `cold`; a touch during `promoting` waits for the one promotion and does not start a second.
- `MEDULLA-OBJECT-STORAGE-BACKEND-R008`:
  - Tests: `crates/medulla-persistence/src/cost/resource_stats.rs::tests::object_accounting_survives_restart` (L2) and `benches/object_store_cost.rs::cost_model_matches_measured_requests` (L5 bench). (planned)
  - Fixture: a 1 MiB seeded graph exported cold in the object store of `benches/object_store_cost.rs` (local-filesystem emulation) with the default prices; a tenant `t1` and a tenant `t2` each with 3 graphs.
  - Asserts: `monthly_cold_cost_usd(1_048_576, 0.0, 6, 1_048_576, defaults)` <= 0.00003 and with 1.0 promotion <= 0.00010; the measured GET and LIST count of one promotion is within 10 percent of the model's requests; tenant pages sum to the per-graph pages for the 6 graphs; counters read equal after a restart; the baseline file has no `null` dimension.
  - Negative: a price of -1 refuses `KNOB_OUT_OF_RANGE` at startup; a tenant principal reading another tenant's row gets an empty page; a counter write after shutdown does not decrease any value.

## Tests for the competitive-gap rows

| Row | Test | Level | Proves |
|---|---|---|---|
| `MEDULLA-OBJECT-STORAGE-BACKEND-R007` | new: `crates/medulla-persistence/src/graph_tier.rs::tests::crash_at_each_tier_edge_recovers` (L2) and new: `benches/cold_tier_scale.rs::cold_tier_receipt` (L5 bench). (planned) | L2 | Object storage as the cold tier of an idle graph: the asserts of the test-spec entry hold. |
| `MEDULLA-OBJECT-STORAGE-BACKEND-R008` | `crates/medulla-persistence/src/cost/resource_stats.rs::tests::object_accounting_survives_restart` (L2) and `benches/object_store_cost.rs::cost_model_matches_measured_requests` (L5 bench). (planned) | L2 | Cost per graph is measured, not estimated: the asserts of the test-spec entry hold. |

- `MEDULLA-OBJECT-STORAGE-BACKEND-R009`: planned L4 `tests/test_released_object_store.py::test_a_second_server_reads_what_the_first_wrote`.
