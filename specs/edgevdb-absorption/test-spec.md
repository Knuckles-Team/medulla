# MEDULLA-EDGEVDB-ABSORPTION test-spec

Test contract for the rows of `MEDULLA-EDGEVDB-ABSORPTION`. Positive,
negative, integration, and quality proof. Each test names its row and the
acceptance scenario it proves.

## Positive

- **T-001** (`R001`): the named recall benchmark (`crates/medulla-ann/benches/recall.rs`)
  reports recall@10 at narrow `ef` at or above the existing bar pattern (>= 0.95 against
  brute force) with a measured improvement over the recorded pre-change baseline on the same
  fixture. Proves US1 scenario 1.
- **T-002** (`R002`): the ANN kNN beam and `expand_hops` reuse worker-scoped pooled scratch
  with generation marks; the steady-state hot path allocates no visit container per query,
  and results and ordering are identical to the pre-change path. Proves US2 scenarios 1-2.
- **T-003** (`R003`): a corrupt derived-index generation is refused from serving, a bounded
  audited rebuild re-derives it from authoritative shard state, an audit event names the
  trigger, and reads are safe after materialization. Proves US3 scenario 1.

## Negative

- **T-004** (`R001`): with diversity selection inactive, construction and search behavior is
  identical to the pre-change path, and the optional fail-closed `PrunePolicy` is unchanged.
  Proves US1 scenario 3.
- **T-005** (`R002`): N concurrent queries through one pool keep their visit marks independent;
  a stale mark from another query is impossible, and no query observes another's visited set.
  Proves US2 scenario 3 and the edge case "pool reuse across queries".
- **T-006** (`R003`): a rebuild that cannot complete keeps the typed refusal state and serves
  nothing from the corrupt generation; redb's `Durability::Immediate` fsync authority is
  unchanged and no per-store CRC-32 layer is added. Proves US3 scenario 2 and the persistence
  edge case.

## Integration

- **T-007** (`R001`, `R008`, `R039`): a served vector search under tenant, purpose and
  row-level-security prefilters returns the `k`-or-typed-shortfall contract unchanged with a
  diversity-built index; only construction quality moved. Proves US1 scenario 2.
- **T-008** (`R003`, `R009`, FQR-07): the rebuild trigger fires during active writes under
  the existing index-lifecycle fence; the rebuild re-derives from authoritative state and
  serving resumes through the typed reopen/partial-materialization state. Proves US3 scenario 1
  under concurrency.

## Quality and release proof

- **T-009** (guardrail non-goal, SC-003): the per-row landing review and the program-level landing scan confirm no
  do-not-absorb artifact (int8 traversal, adaptive-`ef`, fallback embedder, C ABI/ctypes SDK
  layer) entered `crates/medulla-ann`, and any copied code carries attribution (none expected).
  Proves SC-003.
- **T-010** (program): the no-duplicate-authority check stays green — one construction path,
  one pool type per worker scope, one rebuild trigger wiring into the existing
  rebuildable-projection machinery; no second ANN stack, index registry, or checksum layer.
  Proves SC-002. Release proof: the named benchmark and bound tests run in the crate's CI
  feature set, and the recorded baseline comparison is attached as landing evidence.
