# MEDULLA-OBJECT-STORAGE-BACKEND — Implementation plan

Governing spec: [spec.md](spec.md). Rows: [requirements.md](requirements.md).

## Summary

One physical store layer with two backends. `crates/medulla-storage` already binds owner-store authority per write transaction (`MEDULLA-DURABLE-KERNEL-R021`) and keeps a layout lineage registry with typed upgrade refusal (`MEDULLA-DURABLE-KERNEL-R003`). The object-store backend is a new physical binding under that same authority: immutable content-addressed segments, one immutable manifest per version, and one mutable `HEAD` updated by a conditional put. Consensus, placement, resharding and idempotency stay above the store layer and key off engine versions.

```text
server bootstrap
  -> open_persistence               crates/medulla-server/src/server_startup.rs
  -> StorageBackendSpec::admit      crates/medulla-storage-backend-spec/src/lib.rs
  -> ObjectStoreBackend             crates/medulla-persistence/src/object_store_backend.rs
  -> StorageBackendSpec::admit      crates/medulla-storage-backend-spec/src/lib.rs
  -> ObjectStoreBackend             crates/medulla-persistence/src/object_store_backend/mod.rs
  -> ObjectFetcher / ObjectArchive  crates/medulla-storage/src/object/
  -> object_store crate trait       S3-compatible root
```

No new consensus, no new writer authority and no parallel layout registry.

## Technical Context

- **Language/Version**: Rust 2021 edition on the pinned toolchain; Python 3.14 (floor 3.12) for served tests.
- **Primary Dependencies**: `crates/medulla-storage`, `crates/medulla-persistence`, `crates/medulla-persistence-ops`, `crates/medulla-server`, and the `object_store` crate already used by `crates/medulla-server-blob`. No new third-party dependency.
- **Storage**: one object root per deployment, laid out as `<root>/<tenant>/<graph>/{HEAD,manifests,segments}` and `<root>/archive/`; the local redb store stays the cache and the default.
- **Testing**: Rust tests in `crates/medulla-storage/tests/` (L2) and `crates/medulla-persistence/src/object_store_backend/tests.rs` (L3); served Python tests under `tests/test_object_storage_*.py` (L4); a nightly bench (L6).
- **Target Platform**: Linux x86_64 and aarch64.
- **Project Type**: Storage and persistence additions to the existing engine crates.
- **Performance Goals**: A graph copy runs within p50 400 ms and p99 1,500 ms per 100,000 elements; the open cost is guarded by the cost gate.
- **Constraints**: Commit before ack. A read never writes the root. A refusal precedes every effect. Memory under 128 MiB for a graph copy.
- **Scale/Scope**: 9 rows over 6 user stories, 7 `FR-` labels and 5 `SC-` labels.

## Constitution Check

- **R-I. The engine is native Rust and the only fact store**: pass. The object root holds the engine's own durable copy.
- **R-II. Every wait has a deadline**: pass. Each object-store request runs under the client default timeout (research D-4). The open fetch sends one request at a time.
- **R-III. Every row sets budgets and names a benchmark**: pass. `benches/graph_copy.rs` and `benches/object_store_cost.rs` carry the budgets.
- **R-IV. Crates are small, layered and cut over hard**: pass. Pure object logic sits in `medulla-storage`; the `PersistenceBackend` implementation that wraps `RedbBackend` sits in `medulla-persistence`.
- **Organization standards**: pass. Rows follow the spec standard and the ecosystem boundaries.

## Project Structure

```text
crates/medulla-storage-backend-spec/src/lib.rs             existing: StorageBackendSpec and admission
crates/medulla-storage/src/object.rs                   new: module root
crates/medulla-storage/src/object/                     new: manifest.rs, fetch.rs, archive.rs, counting.rs
crates/medulla-persistence/src/object_store_backend.rs new: ObjectStoreBackend
crates/medulla-storage-backend-spec/src/lib.rs             existing: StorageBackendSpec and admission
crates/medulla-storage-layout/src/object/mod.rs               new: module root
crates/medulla-storage/src/object/                     new: fetch.rs, commit.rs, rows.rs, archive.rs, counting.rs
crates/medulla-persistence/src/object_store_backend/   new: mod.rs (ObjectStoreBackend), client.rs, shard_publisher.rs
crates/medulla-persistence-ops/src/store_upgrade/graph_copy.rs  new: copy_graph
crates/medulla-persistence/src/redb_backend/backend_shard_routes.rs  existing: paged export beside the snapshot export
src/operator_command.rs                                existing: graph-copy verb
benches/object_store_cost.rs, benches/graph_copy.rs    new: nightly benches
tests/test_object_storage_*.py                         new: served tests
crates/medulla-persistence/src/graph_tier.rs   new       tier machine (R007)
benches/cold_tier_scale.rs                     new       tier receipt (R007)
crates/medulla-persistence-auxiliary-stores/src/cost/resource_stats.rs   existing  per-tenant object accounting (R008)
```

## Phase 0: Research

No unknowns block planning. [research.md](research.md) holds the grounding, assumptions and sweeps.

## Phase 1: Design

Design answers:

- **Owner.** Medulla, sole owner. Backend spec in `crates/medulla-storage-backend-spec` (`src/lib.rs`) and object layout in `crates/medulla-storage` (`crates/medulla-storage-layout/src/object/rows.rs`); `ObjectStoreBackend` in `crates/medulla-persistence`; bootstrap selection in `crates/medulla-server/src/server_startup.rs`; fetch and archive in `crates/medulla-storage-layout/src/object/fetch.rs`; graph copy in `crates/medulla-persistence-ops`.
- **Cohesion.** One declared, typed backend under the existing multi-raft consensus, placement and resharding authorities: one layout registry, one S3 client, no writer authority beyond Raft.
- **Dependency direction.** `medulla-persistence` and `medulla-server` point down to `medulla-storage`; the persistence object-store crate stays below the consensus layer. No second engine.
- **Interface depth.** The backend is chosen by the declared setting at bootstrap, not per call; commit-before-ack over immutable versioned segments is one path all writes share.
- **Special cases.** `local` or no setting opens the redb store unchanged; a mis-declared store is refused before any effect; the local store remains the default; the comparative cost gate counts cross-shard federation actions a single-store harness cannot express.
- **State.** Immutable versioned segments in the object store hold the durable state; every storage operation has a measured cost across releases.
- **Environment.** The backend setting is supplied by Arbora and the deployment, not read inside the engine crates; cost-gate numbers come from the nightly bench harness, not from configuration.


1. **Compare-and-set manifest publish, not a second consensus layer.** Object-store conditional writes give the atomic publish. Raft stays the authority for anything cross-node.
2. **Bounded re-fetch for a cold open.** A cold node fetches the current version's closure and skips full history; history stays reachable by version.
3. **One S3 client.** Object access reuses the `object_store` trait the blob and cold-tier code already use.
4. **Layering.** Pure object logic in `medulla-storage` serves both the backend and the recovery archiver; the backend that wraps `RedbBackend` lives at the persistence level.
5. **The cost gate is a release gate.** One bounded regression guard covers the fixed open cost; it never runs in a pull request.

- **Owner:** medulla owns the durable store, so every row stays in this repository.
- **Cohesion:** the backend spec, object layout, fetch, publish and archive change together in `crates/medulla-storage/src/object`. The wrapper over the local store lives apart in `crates/medulla-persistence/src/object_store_backend`.
- **Dependency direction:** `medulla-persistence` calls `medulla-storage`, and `medulla-store` reaches the publisher only through `CommitPublisher` in `crates/medulla-store/src/redb_store/commit_publish.rs`.
- **Interface depth:** callers see `StorageBackendSpec::admit`, `ObjectStoreBackend` and `ObjectArchive`. `ObjectFetcher` and `ObjectPublisher` stay internal to them.
- **Special cases:** every commit kind publishes one `BatchSegmentEntry` at the shard seam, so no commit path has its own branch.
- **State:** none; the root state is an immutable manifest chain and a monotone `HEAD` version, with no lifecycle.
- **Environment:** `MEDULLA_STORAGE_BACKEND` and `MEDULLA_ARCHIVE_BACKEND` hold a `StorageBackendSpec` with secret references, and the specified key `object_store.open_parallel_fetches` (not yet built, R004) bounds the open fan-out.

Data entities are in [data-model.md](data-model.md); the shortest served proof is in [quickstart.md](quickstart.md).

### Competitive-gap rows (`MEDULLA-OBJECT-STORAGE-BACKEND-R007`, `MEDULLA-OBJECT-STORAGE-BACKEND-R008`)

- `MEDULLA-OBJECT-STORAGE-BACKEND-R007`: chosen design: one explicit four-state machine and the existing worth function for demotion order; a per-graph flag pair is rejected because it allows impossible combinations. Rejected: keeping the older `ColdTier` trait as a second cold path is rejected, because the object backend already holds the verified root.
- `MEDULLA-OBJECT-STORAGE-BACKEND-R008`: chosen design: counts keyed by owning tenant from the existing counting wrapper and prices as knobs; reading prices from a provider is rejected because prices change outside releases. Rejected: estimating cost from bytes alone is rejected, because requests and egress dominate the cost of a promotion.

The seven answers above stay true: each row has one owner in this repository, adds no layer, and the state machines named in the rows are explicit.

## Phase 2: Task approach

`tasks.md` holds one task per row, producer first. The backend spec precedes the read path; the commit path precedes the copy and shared-root rows. The archive (T007) runs in parallel.

## Complexity Tracking

none

## Build contract

- `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --check` pass for every touched crate.
- The architecture, complexity and duplication gates of `.config/pre-commit.yaml` pass with no baseline entry and no suppression.
- The no-duplicate-authority check confirms the object-store binding shares the store-authority chokepoint and never bypasses it.
- Spec rows pass `spec-standard`, `plan-conformance` and `spec-decomposition` with zero findings.
- Release proof follows `MEDULLA-CONTRACT`.
- `MEDULLA-OBJECT-STORAGE-BACKEND-R007`: `cargo test -p medulla-persistence --lib crash_at_each_tier_edge_recovers` and `cargo bench -p medulla-persistence --bench cold_tier_scale`.`
- `MEDULLA-OBJECT-STORAGE-BACKEND-R008`: `cargo test -p medulla-persistence --lib object_accounting_survives_restart` and `cargo bench -p medulla-persistence --bench object_store_cost`.`

## Production caller chain

- `Shard::open` (`crates/medulla-store/src/redb_store/shard.rs:226`) to `admit_backend_setting` (`shard.rs:1062`) to `StorageBackendSpec::admit` (`crates/medulla-storage-backend-spec/src/lib.rs:143`).
- `open_persistence` (`crates/medulla-server/src/server_startup.rs:474`) to `resolve_object_store_client` (`crates/medulla-persistence/src/object_store_backend/client.rs`, R002.2) to `ObjectStoreBackend::open` to `ObjectFetcher::materialize`.
- `Shard::open` (`crates/medulla-store/src/redb_store/shard.rs:234`) to `admit_backend_setting` (`shard.rs:1274`) to `StorageBackendSpec::admit` (`crates/medulla-storage-backend-spec/src/lib.rs`).
- `open_persistence` (`crates/medulla-server/src/server_startup.rs:491`) to `resolve_object_store_client` (`crates/medulla-persistence/src/object_store_backend/client.rs`, R002.2) to `ObjectStoreBackend::open` to `ObjectFetcher::materialize`.
- Served Python proofs (R002.1, R004.1) start engines through `spawn_object_store_engine` of the loopback object-store fixture `tests/_loopback_object_store.py` (R002.3); `OperatorCommand::run` (`src/operator_command.rs`) to `StoreUpgradeVerb::Layouts` prints the pinned layout digests the fixture's spec names.
- `commit_mutation_body` (`crates/medulla-server-mutation/src/mutation/commit_entry.rs:343`) to `PersistenceBackend::commit_mutation_batch` (`crates/medulla-server-api/src/api/persistence.rs:281`) to `ObjectStoreBackend::commit_mutation_batch`.
- `OperatorCommand::run` (`src/operator_command.rs:147`) to `copy_graph`.
- Obsolete paths to delete: none. `StorageBackendSpec::admit` already admits a valid `object_store` spec.
- `MEDULLA-OBJECT-STORAGE-BACKEND-R007`: the idle sweep `offload_cold_tenants` (`crates/medulla-persistence/src/cold_offload.rs`) → the new tier machine `next_tier` (`crates/medulla-persistence/src/graph_tier.rs`) → `copy_graph` export and `ObjectStoreBackend::restore_into` (`crates/medulla-persistence/src/object_store_backend/mod.rs`); a served request → the registry open (`crates/medulla-core/src/registry.rs`) → the promote hook of the same machine.
- `MEDULLA-OBJECT-STORAGE-BACKEND-R008`: `CountingObjectStore` (`crates/medulla-storage-layout/src/object/counting.rs`) wrapped around the attached store in `attach_configured_object_store` → the per-tenant counters in `crates/medulla-persistence-auxiliary-stores/src/cost/resource_stats.rs` → served `ResourceStats`; the baseline fill → `benches/object_store_cost.rs`.

## Cross-repo seams

none
