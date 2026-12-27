# Operations runbook

Everything an operator needs to run Medulla as a durable database: the deployment
tiers, the full env-var catalog for every listener and knob, backup and restore,
RBAC, encryption-at-rest, and how to turn each modality on. For the per-client connect recipes
see [`interfaces/connecting.md`](../interfaces/connecting.md); for the storage internals see
the [architecture](../architecture/engine.md) pages.

## 1. One build + opt-in layers (feature bundles)

The engine is **one build** (CONCEPT:MEDULLA-KG.sharding.deployment-tiers): `cargo build` (== `--features full`) is the whole
full-featured engine — every MAIN feature that compiles without an external GPU/robotics toolchain.
Two opt-in layers stack on top. **The invariants still hold** (asserted by `cargo tree`): the main
build links **no openraft** (that is the `cluster` layer) and **no cudarc/rustdds** (that is the
`full-extras` layer); it links DataFusion (SQL is a main feature now). It targets Raspberry Pi 4+.

| Build | What it is | Typical target |
|-------|-----------|----------------|
| **main** (`default` = `full` = `all`) | The whole single-node DB: redb-authoritative + Cypher + SQL/DataFusion + GraphQL + ANN + RDF/SPARQL/OWL + TSDB + blob + KV + full-text + GeoSPARQL + federation + spatial/tensor/stream + WASM UDF + security + obs + the whole wire family (`pgwire`/`mysql`/`mssql`/`sqlite`/`bolt`/`redis`/`amqp`/`mqtt`/`stomp`) + `numeric` + `kvcache-server` + `broker` | anything single-node, Raspberry Pi 4+ → workstation |
| **+ `cluster`** | main + in-engine Raft replication (EG/AU-KG.ingest.source-sync-canonical) + distributed compute + cross-shard 2PC | not startable as a cluster in this version |
| **+ `full-extras`** | main + `gpu-cuda` + `ros2-bridge`/`ros2-dds` | GPU / robotics |

```bash
cargo build --release                        # the main build (== --features full)
cargo build --release --no-default-features --features cluster,ast-extended      # cluster layer
cargo build --release --no-default-features --features full-extras,ast-extended  # GPU/ROS2 layer
# a la carte: pick exactly the surfaces you want
cargo build --release --no-default-features --features "server pgwire bolt-wire promql traces security"
```

The whole wire family — `pgwire`, `mysql-wire`, `mssql-wire`, `sqlite-wire`, `bolt-wire`,
`redis-wire`, `amqp-wire`, `mqtt-wire`, `stomp-wire` — plus `broker`, `obs`, `otel`, `otel-export`,
`shacl`, `shex`, `nl-query`, `geosparql`, `federation-search`, `kvcache-server` are all part of the
one main build now. Only `raft`/`compute-dist` (the `cluster` layer) and `gpu-cuda`/`ros2-*` (the
`full-extras` layer) are opt-in. See [one build, opt-in layers](../architecture/tiers.md).

## 2. Core process configuration

| Var / flag | Purpose | Default |
|------------|---------|---------|
| `--persist-dir` / `GRAPH_SERVICE_PERSIST_DIR` | Durable redb store and request-replay ledger directory. **Required for served mode.** | (none) |
| `--socket-path` / `GRAPH_SERVICE_SOCKET` | Native UDS listener path (the primary transport). | per-platform default |
| `--tcp-addr` / `GRAPH_SERVICE_TCP_ADDR` | Native TCP listener; a routable bind requires TLS. | disabled |
| `GRAPH_SERVICE_TLS_CERT` / `GRAPH_SERVICE_TLS_KEY` | PEM server identity for native TCP TLS. Both are required together. | (none) |
| `GRAPH_SERVICE_TLS_CLIENT_CA` | Optional client CA bundle; setting it requires mTLS. | (none) |
| `GRAPH_SERVICE_AUTH_SECRET` | Non-empty HMAC secret for `eg2.` plus protocol-specific credential derivation. Changing it hides every media record stored before (see `../architecture/modality_serving.md`). **Required.** | (none) |
| `MEDULLA_ENCRYPTION_KEY` | Encryption-at-rest key material for the values of the graph tables (feature `security`); [what it covers](#what-the-encryption-key-covers). Keep it in the deployment secret/KMS boundary; it is never persisted or logged. Required before the first start if the server stores [media records](../architecture/modality_serving.md#live-graph-service). | (none) |
| `MEDULLA_ENCRYPTION_KEY_ID` | Stable, non-secret KMS object identifier pinned into each encrypted shard and backup manifest. Existing single-secret deployments default to `legacy`; changing it is an explicit offline rotation boundary. | `legacy` |
| `MEDULLA_ENCRYPTION_KEY_VERSION` | Stable, non-secret key version pinned beside the encryption canary. Existing single-secret deployments default to `1`; changing it is an explicit offline rotation boundary. | `1` |
| `MEDULLA_ENCRYPTION_REQUIRED` | Missing-key posture: `off` / `warn` / `on`. Unset/unrecognized ⇒ `warn`; `on` refuses startup before writer/listener admission. | `warn` |
| `MEDULLA_REQUIRE_OIDC` | MANDATORY-OIDC posture (since 2026-07-22). Unset/unrecognized ⇒ **required**: refuses to start without a configured OIDC verifier. `false`/`0`/`no`/`off` is the explicit, deliberate local/dev opt-out. See [deployment.md § Migrating to OIDC-required](../deployment.md#migrating-to-oidc-required). | **required** |
| `MEDULLA_OIDC_JWT_ISSUER` / `_AUDIENCE` / `MEDULLA_OIDC_JWKS_URL` | Keycloak realm issuer / audience / JWKS URL. **Required unless `MEDULLA_REQUIRE_OIDC` is explicitly opted out.** | (none) |
| `MEDULLA_AUDIENCE` | Exact non-empty request audience. **Required.** | (none) |
| `MEDULLA_TENANT` | Exact non-empty request tenant. **Required.** | (none) |
| `MEDULLA_POLICY_VERSION` | Exact non-empty authorization-policy revision. **Required.** | (none) |
| `MEDULLA_SIGNER_KEYS_JSON` | Runtime secret map of trusted operation signer ids to HMAC keys. **Required.** | (none) |
| `MEDULLA_IDLE_SHUTDOWN_SECS` | Auto-shutdown after idle (edge/serverless). | off |

> **Strict listener boundary.** A bare auxiliary enable token or port binds
> `127.0.0.1`, never `0.0.0.0`, and every non-loopback auxiliary bind is rejected.
> Routable native MessagePack TCP requires TLS/mTLS. Place a co-located
> authenticated TLS gateway in front of an auxiliary protocol when remote access
> is required.

## 3. Listener / env-var catalog

Every listener is opt-in (feature **and** address must be set). Full connect examples in
[`connecting.md`](../interfaces/connecting.md).

| Surface | Feature | Listen-addr env (flag) | Default | Aux env |
|---------|---------|------------------------|---------|---------|
| Native client (UDS/TCP/TLS) | (core; TLS in `server-tls`, included by `full`) | `GRAPH_SERVICE_SOCKET` / `GRAPH_SERVICE_TCP_ADDR` | platform runtime UDS; TCP disabled | `GRAPH_SERVICE_AUTH_SECRET`, `GRAPH_SERVICE_TLS_*` |
| Postgres wire | `pgwire` | `MEDULLA_PGWIRE_ADDR` | `127.0.0.1:5433` | `MEDULLA_PGWIRE_AUTH`, `…_PGWIRE_GRAPH` |
| MySQL wire | `mysql-wire` | `MEDULLA_MYSQL_ADDR` | `127.0.0.1:3306` | `MEDULLA_MYSQL_AUTH`, `…_MYSQL_GRAPH` |
| MSSQL wire | `mssql-wire` | `MEDULLA_MSSQL_ADDR` | `127.0.0.1:1433` | `MEDULLA_MSSQL_GRAPH` |
| SQLite NDJSON | `sqlite-wire` | `MEDULLA_SQLITE_ADDR` | (the operator's port) | `MEDULLA_SQLITE_GRAPH` |
| Bolt wire (Neo4j) `MEDULLA-KG.query.bolt-wire-protocol` | `bolt-wire` | `MEDULLA_BOLT_ADDR` | `127.0.0.1:7687` | signed `eg2.` session request binds the graph; no graph/auth-mode env |
| Redis RESP wire `MEDULLA-KG.ontology.resp2-resp3-codec-round` | `redis-wire` | `MEDULLA_REDIS_ADDR` | `127.0.0.1:6379` | `AUTH <principal> <hex(HMAC-SHA256(GRAPH_SERVICE_AUTH_SECRET, "redis:" + principal))>`; isolated pseudonymous keyspace |
| AMQP broker `MEDULLA-275` | `amqp-wire` | `MEDULLA_AMQP_ADDR` | `127.0.0.1:5672` | `MEDULLA_AMQP_GRAPH` |
| MQTT broker `MEDULLA-281` | `mqtt-wire` | `MEDULLA_MQTT_ADDR` | `127.0.0.1:1883` | `MEDULLA_MQTT_GRAPH`, `…_MQTT_EXCHANGE` |
| STOMP broker `MEDULLA-KG.ontology.stomp-frame-codec-unit` | `stomp-wire` | `MEDULLA_STOMP_ADDR` | `127.0.0.1:61613` | `MEDULLA_STOMP_GRAPH`, `…_STOMP_EXCHANGE` |
| S3 REST (object store) `MEDULLA-KG.ontology.object-put-get-head` | `s3-api` | `MEDULLA_S3_ADDR` | `127.0.0.1:9000` | `MEDULLA_S3_ACCESS_KEY`, `…_S3_SECRET_KEY` |
| Shared KV-cache HTTP `MEDULLA-KG.backend.is-configured-so-co` | `kvcache-server` | `MEDULLA_KVCACHE_ADDR` | `127.0.0.1:9130` | `MEDULLA_KVCACHE_TOKEN` |
| SPARQL HTTP + `/nl` | `sparql-http` (+ `nl-query`) | `MEDULLA_SPARQL_ADDR` (`--sparql-addr`) | `127.0.0.1:7878` | `MEDULLA_SPARQL_DEFAULT_GRAPH`, `…_SPARQL_SERVICE_ALLOW`; NL: `…_NL_ENDPOINT`, `…_NL_MODEL`, `…_NL_API_KEY_ENV`, `…_NL_READ_TIMEOUT_SECS`, `…_NL_EXTRA_BODY` |
| GraphQL SSE | `graphql` | `MEDULLA_GRAPHQL_ADDR` (`--graphql-addr`) | `127.0.0.1:7879` | `MEDULLA_GRAPHQL_MAX_CONNECTIONS`, `MEDULLA_GRAPHQL_MAX_SESSION_SECS` |
| Obs: logs + PromQL + traces + VRL | `obs`/`promql`/`traces` | `MEDULLA_OBS_ADDR` (`--obs-addr`) | `127.0.0.1:5080` | `MEDULLA_OBS_FLUSH_RECORDS` |
| Federated search `MEDULLA-KG.ontology.federation-client` | `federation-search` | `MEDULLA_FEDERATED_ADDR` (`--federated-addr`) | `127.0.0.1:7900` | `MEDULLA_FEDERATION_PEERS`, `…_FEDERATION_ALLOW` |
| Prometheus `/metrics` | `metrics` (default) | `GRAPH_SERVICE_METRICS_ADDR` (`--metrics-addr`) | `127.0.0.1:9101` | — |
| OTLP span **export** | `otel` | `MEDULLA_OTLP_ENDPOINT` | (off) | — |

### Operational tuning knobs

| Var | Effect |
|-----|--------|
| `MEDULLA_REDB_GROUP_LINGER_US` / `…_REDB_GROUP_SHALLOW` | Group-commit micro-linger window / shallow batch (MEDULLA-024). |
| `MEDULLA_STORAGE_SCRUB_SECS` / `…_STORAGE_SCRUB_ROWS` | Background node-payload scrub (EH-384): seconds between passes (default `300`, `0` = off) / node payloads one pass opens per shard (default `4096`). Read-only MVCC walk with a durable resume cursor; each unreadable row is logged by graph and node id and counted on `medulla_storage_scrub_unreadable_total{cause}`. |
| `MEDULLA_REDB_FLUSH_THRESHOLD` / `…_REDB_SHARDS` | redb flush threshold / shard count. Every K uses `graph-<n>.redb`; K=1 is `graph-0.redb`. |
| `MEDULLA_MAX_PROCS` | The number of cores that every pool of the engine is sized for: a positive whole number. Empty: the CPU limit of the container (or the cores of the host), less a tenth. A number above the limit counts as the limit; anything else refuses the start. `Health` shows the number and where it is from under `readiness.warmups`, entry `cores`. |
| `MEDULLA_MAX_INFLIGHT` / `…_MAX_INFLIGHT_PER_GRAPH` | Admission control / back-pressure. |
| `MEDULLA_READ_RESERVED` | Reserved read-admission lane (MEDULLA-KG.coordination.reserved-read-lane) — keep reads fast under a write firehose. |
| `MEDULLA_RESULT_CACHE_CAP` | Version-keyed result-cache capacity (KG-2.233). |
| `MEDULLA_CYPHER_PLAN_CACHE` | Process-wide Cypher AST/plan-cache capacity, keyed on query text (`0` disables). Schema-independent — never invalidated by a write. |
| `MEDULLA_SLOW_QUERY_MS` | Slow-query log threshold. |
| `MEDULLA_INDEXED_PROPERTIES` / `…_INDEXED_JSON_PATHS` | Secondary index hints (+ `…_MAX_*` caps). |
| `MEDULLA_MEMORY_BUDGET` / `…_TENANT_BUDGET` / `…_MEMCAP_INTERVAL` / `…_BUDGET_INTERVAL` | Per-tenant memory budget + autoscale signals (MEDULLA-KG.compute.lane-v, `cost`). |
| `MEDULLA_COLD_OFFLOAD_SECS` | Cold-tier offload idle threshold (KG-2.233 `cold-tier`). |
| `MEDULLA_TXN_TTL_SECS` / `…_TXN_MAX_PER_AGENT` / `…_TXN_MAX_PER_GRAPH` | Interactive-transaction TTL / caps. |
| `MEDULLA_MAX_NODES_PER_GRAPH` / `…_MAX_RESPONSE_NODES` | Nodes per graph above which `medulla_nodes_over_cap` counts and the server warns (the graph stays whole) / response cap. |
| `MEDULLA_MAX_REQUEST_BYTES` / `…_MAX_RESPONSE_BYTES` | Native protocol frame limits (bounded by a hard engine ceiling). |
| `MEDULLA_CONNECTION_IO_TIMEOUT_SECS` / `…_TLS_HANDSHAKE_TIMEOUT_SECS` | Native connection `I/O` and TLS-handshake deadlines. The connection deadline closes a silent client only while none of its requests is in flight. |
| `MEDULLA_GRAPHQL_MAX_CONNECTIONS` | GraphQL SSE process-wide cap across handshakes and sessions; `1..=10000`, default `128`, outside the range fails startup. |
| `MEDULLA_GRAPHQL_MAX_SESSION_SECS` | Maximum GraphQL SSE session lifetime before a newly signed eg2 request is required; `1..=3600` seconds, default `300`, outside the range fails startup. |
| `MEDULLA_TENANT_CATALOG` | `1` creates the tenant catalog `catalog.redb`, which online moves of graphs need. An existing file is used without this setting. |
| `GRAPH_SERVICE_DECAY_HALF_LIFE` / `…_DECAY_FLOOR` / `…_DECAY_INTERVAL` | Ebbinghaus fact-decay (agent memory). The periodic sweep changes memory and not the store, so leave the interval at `0`, its default. |

## 4. Backup and restore (CONCEPT:MEDULLA-KG.sharding.reshard-on-restore)

The redb-authoritative store supports **online** consistent backups without
a global stop-the-world. Each attempt brackets the per-shard MVCC copies with
cryptographic change tokens for the admin saga ledger and cross-shard
prepare/decision state. A transition during the copy leaves the attempt unpublished
and the caller retries. A complete bundle contains the portable graph shard set,
`admin-mutations.redb`, the non-shard durable stores a restore is incomplete without
(`rbac.redb`, `kv.redb`, `node_info.redb`, `catalog.redb`), and `MANIFEST.json` with
aggregate graph, receipt, encrypted recovery-plan and cross-shard-decision counts plus
exact portable-file digests. The manifest is file-synced and atomically published only
after those stores validate.

**Read the manifest's scope before trusting a restore.** `stores` gives every store one state:

| State | Meaning |
|---|---|
| `contained` | The bundle holds a copy, with its row count. |
| `derived` | Not in the bundle; the restored engine builds it again. |
| `foreign` | The content lies in an object store outside the engine. The entry names the place and a digest over the files. Back that store up yourself. |
| `empty` | The engine had no such store. |
| `missing` | The engine had it and the bundle does not hold it: the analytics jobs (`jobs.redb`) and the store of the observability service. |

The files (`blob.redb`), the objects of the S3 service, the time series, the statecharts and the
scheduler policy are in the bundle. The answers of `Backup` and `Restore` and the output of the
restore command repeat in sentences (`notices`) what the bundle does not hold. A store file that the
engine does not know stops the backup. A file that is stored while the backup runs can be in the
bundle without its record; the record is then not in the bundle either. While a backup runs, `BlobGc`
is refused with `BACKUP_RUNNING`.

The manifest also names the state of the bundle: `collecting`, `sealed` or `failed`. A restore opens a
sealed bundle only (`BUNDLE_INCOMPLETE`); make the backup again otherwise.

A bundle of 3.3.5 or earlier holds stores of an earlier format. A restore refuses it with
`STORE_FORMAT_TOO_OLD` and restores nothing; the release that made it still restores it. A bundle whose `bundled_stores` map is
**empty** was written before this scope was declared: restoring it brings back graph
shards and coordinator receipts only, and the engine comes up with NO RBAC/identity
state — no roles, no grants, no registered identities, and a `Consumed` bootstrap that
cannot be reopened. Treat such a bundle as a graph-only recovery point and re-establish
identity out of band.

**A bundle is as confidential as the store.** It holds the graphs, files and identity records of every
tenant. Whoever can read it can read them all, so give it the protection, access rights and retention
of the data directory. The manifest holds no secret. `MEDULLA_ENCRYPTION_KEY` does not change this: it
seals the values of the graph tables only. The write journal with the content of each write and every
other store lie unencrypted in the data directory and in the bundle
([what the key covers](#what-the-encryption-key-covers)). Use an encrypted volume and an encrypted
place for bundles.

**A bundle decides who has which right.** Its digests find damage. They are not signed, so whoever can
write a bundle can give any account any right in the engine that is restored from it. Take a bundle only
from a place that only the backup may write to.

**A snapshot of a volume is a copy too.** It can keep the identity of every file, and then nothing
tells the engine that it is a copy: it would fire schedules and deliver events beside the first one.
Run this on the snapshot before the first start:

```bash
medulla-server store-upgrade rebind <data-dir> --snapshot --confirm
```

The engine on it is then held until its release (below). It is not needed when the volume itself moves
or the engine restarts. The engine does not recognise a snapshot without this command.

Normal startup accepts only a contiguous canonical `graph-<n>.redb` set. It fails on the unindexed
`graph.redb` of an early release, which this release does not convert.

**Release 3.3.6 needs an empty data directory.** Its store format is new, and it opens no store of
3.3.5 or an earlier release. There is no upgrade in place and
no tested export and import. Load the data again from its sources. To change to 3.3.6:

1. Stop the earlier release and keep its data directory. Never start 3.3.6 on it as a trial: the start is
   refused, so it shows nothing.
2. Name an empty directory in `GRAPH_SERVICE_PERSIST_DIR`, and one in `MEDULLA_SECURITY_STATE_DIR` if you
   set it.
3. Start 3.3.6 and load the data again from its sources.
4. To read the old data, start the earlier release on the kept directory.

Every store file holds the number of its format. The engine and the `store-upgrade` commands read it
before any record, and before they recover, upgrade or create a file. What they find decides the code:

| Code | What it says | What to do |
| --- | --- | --- |
| `STORE_FORMAT_TOO_OLD` with a format number | An earlier release wrote the named stores. No store file was changed, and that release still opens them. | Take an empty directory, or start the earlier release. |
| `STORE_FORMAT_TOO_NEW` with a format number | A later release wrote the named stores. No store file was changed. | Start the later release. |
| `STORE_FORMAT_DAMAGED` | The two rows of a store that hold its format number can not be read or do not agree. It is damage, not another release. | Restore a backup. Do **not** start with an empty directory because of this code. |
| `STORE_RECOVERY_FAILED`, `STORE_UPGRADE_REFUSED` or another code | The store has the format of this release, or names none, and is damaged or refused for the reason in the text. | Restore a backup. Do **not** start with an empty directory because of this code. |

One store of another format refuses the whole directory, also when it lies in a subdirectory or beside
stores of this release. The process ends with an error and creates no new store beside the old one. If a
start of 3.3.6 already keeps `ENGINE_STATE.json` in the directory and a single store of an earlier format
was put there without a clean stop, that one file is first recovered, as the release that wrote it would
do, and then refused.

**Upgrades from 3.3.6 on.** Later releases carry the format of 3.3.6 over. The engine then runs each
registered upgrade when it opens the data directory. It takes its exclusive lock first and checks every
store, on a private scratch copy, for everything that can refuse an upgrade. If one store has a problem,
the start stops with `STORE_UPGRADE_REFUSED` or the code of the problem, names every problem of every
store, and upgrades no store. Without a problem the engine writes a journal under
`<data-dir>/.store-upgrade-staging`. It runs each upgrade as one atomic commit, logs every step as
`store migration: ...` and counts it in `medulla_store_migration_steps_total{step,outcome}`. An
interrupted migration resumes at the next start. The engine first recovers a store that was not closed
cleanly. A file that can not be recovered stops startup with `STORE_RECOVERY_FAILED` and its path, and
the engine leaves that file as it is.

A store file knows the file that it was written to, so an engine does not open a copy, nor a file that
replaced the original. To write a copy back, stop the engine, delete the `.clean` files, and write the
copy into the files that are there: `cp -a <copy>/. <data-dir>`. `cp` keeps an existing file and writes
its content; `mv`, `tar` and `rsync` without `--inplace` put a new file in its place. To open a copy at
its own place, run `store-upgrade rebind` with `--copied-from` naming the original directory. On another
host, or when the original is lost, leave `--copied-from` out: every store must have been closed cleanly,
and the command checks all pages and rows first; `STORE_COPY_NOT_PROVEN` names a store that fails. Do the
same with the directory of `MEDULLA_SECURITY_STATE_DIR` when it was copied too: it holds a store of its
own, and the server does not start before that one is bound.

`store-upgrade inspect` on a stopped directory says for each store what the next start does: `closed
cleanly, a start without an upgrade is short`, `complete, but the next start reads the whole store`, or
`not closed cleanly`. A copy never has a valid marker. While a graph is loading, a request on it, also a
delete, answers `PARTIAL_MATERIALIZATION` with `retryable: true`; repeat it. A service that can not open
its store does not stop the server; the log then has an error `... is NOT running`.

From this release on, a stop ends with exit code 0 and `Shutdown complete` only when every store
is closed. All stores make their closing commit at once, normally within seconds. Then each store
that was written is read once, which can take minutes for a large one; a log line every 10 seconds
names it. Give the engine a termination grace period that is longer than that. If the platform ends
the engine during this reading, no data is at risk and nothing is repaired: only the marker is
missing, and the next start reads that store. Exit code 75 means that a store is not closed or that
a second stop signal ended the wait; the log names the store (`STORE_NOT_CLOSED`) or says
`SHUTDOWN_CUT_OFF`. No answered write is lost then either, and the next start repairs and reads the
store.

An upgrade works on a copy in a folder inside the data directory. Set
`MEDULLA_STORE_UPGRADE_STAGING_DIR` to name another folder. It must have an absolute path, belong
to the user of the server with mode `0700`, be on a local disk that locks files, have room for the
largest store plus a quarter and 64 MiB, and not be in memory while the store is on a disk. The
name of the folder does not matter. A folder that lacks one of these is refused with
`STORE_UPGRADE_STAGING_UNAVAILABLE`, the property it lacks and a command that shows it.

Set `MEDULLA_STORE_AUTO_MIGRATE=false` to run an upgrade by hand instead. The engine then refuses to
start on a store with a registered upgrade and names the command to run. A deployment job may run these
two commands ahead of the engine:

```bash
medulla-server store-upgrade inspect "${GRAPH_SERVICE_PERSIST_DIR:?}"
medulla-server store-upgrade apply "${GRAPH_SERVICE_PERSIST_DIR:?}" --confirm
```

`inspect` runs the same check and changes no store. It ends with one result: `result: ready` has exit
status `0`, and `result: refused` has `1` and lists every problem. It also refuses a set
`MEDULLA_RAFT_NODE_ID`, because this version runs as one server; run the command with the environment of
the server, or that answer is not valid. `apply` upgrades no store while one has a problem; it lists the
problems and does not exit `0`. It is safe to run on every deployment: with nothing to upgrade it changes
no store and exits `0`. The upgrades and the full procedure are printed by
`cargo run -p medulla-storage --example gen_owner_store_formats`, rendered from the layout lineage
registry in `crates/medulla-storage/src/owner/lineage.rs`.

**The tenant catalog.** `catalog.redb` names the shard of every graph that was moved. The
engine does not start when this file is damaged, or when it is missing although a graph was
moved. The error is `TENANT_CATALOG_UNUSABLE`. Do these steps:

1. Stop the engine and copy the whole data directory.
2. Run the command from the error message. It changes nothing and lists what it would write:

    ```bash
    medulla-server store-upgrade catalog-rebuild "${GRAPH_SERVICE_PERSIST_DIR:?}"
    ```

3. An interrupted move can leave a graph on two shards. The command then names both copies
   with their node counts. Choose one with `--graph-on <graph>=<shard>`.
4. Run the command again with `--confirm`, then start the engine.

The command only reads the graph shard files. It keeps the old catalog as
`catalog.redb.unusable-<n>`. A placement for a graph that does not exist yet, and a placement
on another cluster node, are not in the new catalog. `TENANT_CATALOG_IN_USE` and
`TENANT_CATALOG_NOT_ACCESSIBLE` do not mean that the file is damaged: stop the other process,
or correct the access rights.

`CatalogAssign`, `CatalogReassign` and `CatalogRemove` set the route of a graph only and move no
data. For a graph that holds data, use `Reshard`, which moves it. If a route was set wrongly,
assign the former shard again and restart the engine.

The name of a graph gives nobody access. Only a graph of the type `Tenant` records an owning
tenant, and it records the tenant of the caller that created it. A graph of another type is
reached by its creator, by a role with a grant and by an administrator. An administrator gives
a role access to it with one call of the Python client:

```python
client.rbac.add_grant("<role>", {"Graph": "notes"}, "Read")
```

A name that begins with `tenant__` is kept for the graphs of the tenant it stands for. Build it
with `medulla.tenant_graph_name(tenant, base)`: every sign of the id except letters and digits is
written as `-` and hexadecimal digits. `CreateGraph`, a bundle import and a SPARQL update answer
`RESERVED_GRAPH_NAME` when the tenant of the caller is another one, or when the graph type is
not `Tenant`.

Use `"Write"` for write access. A row in the graph keeps its own owner and visibility.

Restore validates all aggregate counts against the copied stores. Coordinator
receipt/idempotency/child links must remain internally bound, and private prepared
plans must remain authenticated ciphertext. Backup and restore command output exposes
only aggregate counts and opaque digests; never store locations, endpoints, graph
content or identity values in operational evidence.

**Online backup** — over the native protocol, while serving:

Provision a dedicated private directory at deployment time and expose its path only
through `MEDULLA_BACKUP_ROOT` (mode `0700` on Unix). The wire request carries a
logical bundle name, never a host path. Without the root, both remote DR methods fail
closed. Backup publication is staged and renamed atomically inside that root.

```jsonc
// Method::Backup  → returns a BackupReport JSON
{ "Backup": { "destination": "scheduled-001", "label": "scheduled" } }
```

A backup and an online move of a graph (`Reshard`, `RebalanceExecute`) refuse each other while one of
them runs. A backup does **not** notice a move that an earlier stop of the server cut off, and a bundle
that holds one may not restore correctly. Before a backup, check whether the server stopped while a
move ran, so that the move never got its report. If so:

1. Send the same move again, with the same graph and the same shard, and wait for its report. It
   finishes the move that was cut off. `"no_op": true` says that no move of this graph is open.
2. Take the backup after that. Keep the last bundle from before the move until a restore of the new
   one into an empty directory has shown the graph.

A graph that refuses writes with `STALE_FENCE` after a move has an unfinished move. Its rows are
complete and can be read. Repeat the same move, and do not rely on a new backup before that.

**Restore** — two paths:

```jsonc
// Method::Restore requires the intended current shard layout and returns an opaque stage_ref.
{ "Restore": { "source": "scheduled-001", "target_shards": 1 } }
```

```bash
# Offline in-place restore CLI (engine stopped). The target K is always explicit.
medulla-server restore --bundle "${BACKUP_BUNDLE:?}" --persist-dir "${GRAPH_SERVICE_PERSIST_DIR:?}" --shards 1
medulla-server restore --bundle "${BACKUP_BUNDLE:?}" --persist-dir "${TARGET_PERSIST_DIR:?}" --shards 8
```

A bundle of 3.3.6 restores also after it was copied to another disk or host. The restore only reads the
bundle. The copy is made in the target directory, which needs the room for it.
A refused restore prints its reason and leaves no store file. After a restore that was killed, run
the same command again; until then the server refuses to start on the directory with
`RESTORE_INCOMPLETE` and names the command. In a build with the `object-store` feature, a restore to a
point in time is complete only after the replay of the archive, so a kill in the replay has the same
result.

A restore carries every table of every graph, the read-audit chains and the observer logs. Before it
reports success it compares the number and the content of the rows of every table in the new files
with those of the bundle, and prints how long the comparison took. A difference refuses the restore
with `MOVE_INCOMPLETE` and names the table and the graph. A graph with an explicit placement in
`catalog.redb` lands on the shard where the engine will look for it. A store that was itself restored
can be backed up and restored again.

A record can name a file that the bundle does not hold. The restore then refuses the bundle; with
`--allow-dangling` (over the wire `allow_dangling`) it goes on and counts these references.

**After a restore the engine is held.** The engine the backup was made from can still run, so the
restored one starts nothing by itself: no schedule fires, no outbox row is delivered, no worker gets
work, and such calls are refused with `ENGINE_HELD`. People can read and write; new events wait. A
restart does not end the hold. `Health` and `/readyz` list it as `engine_hold` with the state `held`
and the reason.

**Check the rights before the release.** Rights and approvals are those of the backup: an account that
lost a right since, or was locked, has it again, and can already read and write while the engine is held.
The answer of the restore says so, and `ReleaseHold` names the time as `rights_from_ms`. Withdraw these
rights again before you let anybody else reach the engine. An administrator with `admin:backup` then ends
the hold:

```jsonc
// What waits: schedules with a passed time, and the outbox rows of each target.
{ "ReleaseHold": {} }
// Release. Without drop_before_ms every waiting row is delivered.
{ "ReleaseHold": { "execute": true, "drop_before_ms": 1767225600000 } }
```

The state is in the file `ENGINE_STATE.json` of the data directory. When that file is lost or cannot be
read, the engine is held as well and the reason says so. Nobody knows then what an earlier release left
out, so the release must name `drop_before_ms` (`DROP_BEFORE_REQUIRED`). A release of an engine that is
not held is refused with `TRANSITION_REFUSED`.

A release is for the whole engine, but the check of the query policies looks only at the graph the request
names: `ReleaseHold` and `Restore` are refused with `POLICY_REWRITE_UNSUPPORTED_QUERY` while a policy of
that graph binds the caller.

A held engine still answers calls that take something away, such as `LPOP` of the Redis interface. Do not
connect a worker that uses a list as its queue before the release.

The published packages know no object root and refuse to start with one; a build with the feature
`object-store` does.

A held engine does not read and does not write a configured object root (`MEDULLA_STORAGE_BACKEND`). A
write to a graph is then refused with `ENGINE_HELD`, because every graph lives there. In an object store
for file content it deletes nothing: `BlobGc` is refused. New file content is still uploaded there, under
the digest of the content, so it changes no file of the other engine. `BlobGc` of the other engine looks
only at the files its own records name, so it does not delete such a file either: the file stays in the
bucket, also when the held copy is thrown away.
The release compares every graph with the object root. If the other engine wrote there since,
`ReleaseHold` names the graphs in `object_root_moved` and refuses with `OBJECT_PUBLISH_STALE`. It also
refuses if the engine of the backup had itself opened from the root and written nothing since. Configure
the object root before the release. Each start on an object root compares as well. It is refused with
`OBJECT_PUBLISH_STALE` when the root has a commit at a version this store already has and the commit is
not in this store, and when the root begins with rows of a later version than this store has. There are
two ways on:

- to have the latest content, start an engine with an empty data directory on the object root;
- to have the content of the backup, configure another, empty object root, start again and release.

Two released engines must never use one bucket. On an object root only the commits of one of them land,
and the other is refused with `OBJECT_PUBLISH_STALE`, also after a restart if it has commits of its own.
On a bucket with file content
`BlobGc` of one deletes files that only the other still names. Give a copy that is to stay a bucket of its
own.

**When every write to one graph is refused with `OBJECT_PUBLISH_STALE`,** the object root has a commit that
the running engine does not know. Either another engine wrote there, or the connection broke after a
commit of this engine had landed. A commit whose answer is lost reads `HEAD` once more and recognises
itself. The refusal remains when that read fails too, and when the store writes `HEAD` only after it was
read. Look for a second engine on the same root and stop it. Then restart this one: it takes the commits
of the root over and accepts writes again, or the start is refused because this store has commits of its
own, with the two ways on that are named above. The write that was answered with an error is then in the
graph, so read before you send it again.

**A graph directory with `manifests/00000000000000000000.json` and without `HEAD`** is what an engine left
that stopped while it began the root of the graph. No start reads it. The next commit of the graph puts
its own first manifest in that place and writes `HEAD`; nothing has to be deleted.

**When audited reads are refused with `AUDIT_UNAVAILABLE`,** look at the entry `audit_chain` in `Health`
or `/readyz`. In the state `failed` it names the store files that do not take their audit lines and the code
of the last refusal; the log has each refusal. Repair that cause, for example a full disk. The engine
writes the queued lines by itself, at the latest 30 seconds later, and takes the reads again. When the
code is `STORAGE_FAULT_LATCHED`, the file is refused until the next start: a stop gives up on its queued
lines after 10 seconds, and they are lost, so note the time and the number of the log. Do not restart for
another cause. Without the entry the queue was full for a moment: send the read again.

**What an object root does not hold.** The read-audit chains and the observer log are only in the data
directory. An engine that starts from the root with an empty directory begins them anew. `AuditVerify`
then answers `ok`, because an empty chain has no broken link: compare `read_entries` with the number you
noted before. Keep the old data directory, or a backup of it, for as long as the audit must be kept.

Stop the old engine first, or make sure that both may act. The times a schedule missed are recorded
as missed and do not fire. Analytics jobs are not in a bundle: a job from before the backup answers
`JOB_NOT_FOUND` and must be submitted again.

A copied data directory is held in the same way after `store-upgrade rebind`. When the engine moves,
add `--retire-source`: the command then needs a stopped engine on the source, no engine starts there
afterwards (`STORE_RETIRED`), and the new one works at once. The command finds a running engine by the
lock on the source directory. On a shared network drive that lock may not reach another host, so stop the
engine there yourself first.

A restore brings back the graph versions of the backup. The numbering then passes versions that clients
read before the restore. After a restore, every client must read again before it sends a write that
expects a version. Restart Arbora and all other clients of the store before they write.

`medulla-server store-upgrade graph-copy` is not a backup. The published packages do not have it; it is in a
build with the feature `graph-copy`. It copies the rows of one graph to an
object root, and not its record of finished requests, its read-audit chain, the observer log, the
cross-shard decisions or the other stores.

The wire request always states `target_shards`; restoring at the bundle's own K is a
1:1 verbatim row import, while a different K re-shards on
restore (MEDULLA-030 routing). A restore ends at the state of the bundle. Only a build with the `object-store` feature archives later
commits and can go on to a named point; see
[Recovery to an earlier point](../deployment.md#recovery-to-an-earlier-point).

Non-redb builds return a clean "not available" error for `Backup`/`Restore` (no panic).

## 5. RBAC (CONCEPT:MEDULLA-KG.compute.feature, feature `security`)

RBAC-at-scale is a pure-Rust policy evaluator: an agent carries a set of **role** names; roles
form an inheritance hierarchy (a role gets every grant of its transitively-reachable parents);
`Grant`s bind a role to a `(resource, action, effect)` triple. `RbacPolicy::evaluate` returns
the winning effect (deny-overrides, most-specific-wins).

- Roles and scopes come from the checked `eg2.` authority envelope; unsigned
  request fields never grant access.
- Administer the policy with `Method::RbacAdmin { op }` (add/remove role, grant/revoke).
- The identity flows through the SQL wires too: a pgwire `user` (SCRAM) becomes the engine ACL
  actor, so **Row-Level Security** (below) applies to every wire query.

A fresh durable policy store denies every ordinary graph and admin action. Its
only admitted mutation is a trusted-signer-backed `RegisterIdentity` in
`__commons__` that registers the checked principal/effective agent itself as
`System`, with no teams, roles, or delegation and exactly the
`security:bootstrap` scope. After that first rule commits, all identity and RBAC
administration requires the normal durable admin policy.

### Who may change the identity store

A scope in the token is needed and is never enough alone. A caller administers, brokers sign-ins,
provisions people or does the first setup when one of these is true as well:

- a role of the identity store gives it the scope, directly, by a group or by a mapping rule;
- it is the System identity of the engine;
- it holds Admin on the engine by a role of its own.

Before the System identity is registered the first setup is open, and never again after that. So register
the broker of a host as a service principal with a role that holds `identity:authenticate`; without it a
sign-in is refused with `IDENTITY_NOT_AUTHORIZED`. The audit trail says in `admitted_by` what let each
caller in.

A directory may provision people for the one provider whose setting names it. It chooses the names of its
groups, so **whoever runs a provider with a mapping rule for an administrating group decides who
administers**. No operation takes the last active administrator away.

`config_json` of a provider is shown to everybody who reads the directory. Keep a secret in the secrets
backend and name it in `secret_ref`; a setting that holds one is refused by its name.

## 6. Security-at-rest, RLS & audit (CONCEPT:MEDULLA-KG.sharding.row-level-security, feature `security`)

| Capability | Enable | Notes |
|------------|--------|-------|
| Row-Level Security (per-agent read/plan-path view filter) | always in served mode | strict/default-deny across every wire; no runtime toggle |
| Encryption-at-rest (values of the graph tables; not the write journal, files, series or other stores) | `security` + `MEDULLA_ENCRYPTION_KEY` | ChaCha20-Poly1305 (RustCrypto — no ring/openssl); rides the redb tier |
| Hash-chained tamper-evident audit log | `security` | over the durable ledger (sha2/hmac) |

### What the encryption key covers

`MEDULLA_ENCRYPTION_KEY` seals the values of the graph tables in the shard files (`graph-N.redb`). It
does not seal the whole data directory. **Keep the data directory and every copy of it on an encrypted
disk.** The server says this in its log when it starts with a key.

Sealed, the values of these tables:

<!-- at-rest:sealed -->
`nodes`, `edges`, `semantic_store`, `change_envelopes`, `content_versions`, `change_cursors`,
`change_blobs`, `change_features`, `change_evidence`, `change_policies`, `change_lineage`,
`resource_reservations`, `resource_hosts`, `resource_fairness`, `resource_disk_policies`,
`capacity_cells`, `capacity_leases`, `capacity_usage`, `capacity_idempotency`,
`repository_enrichment_budgets`, `repository_enrichment_policy_revisions`,
`repository_enrichment_supersessions`, `repository_enrichment_parks`, `work_item_current_plans`,
`work_item_run_checkpoints`, `work_item_effect_receipts`, `work_item_admitted_requests`,
`work_item_claim_capabilities`, `work_item_claim_capability_invocations`,
`native_work_item_authority`, `development_lane_holds`, `development_lane_counters`,
`development_lane_policies`, `development_lane_invocations`, `xshard_prepare`,
`xshard_decision_certificate`.
<!-- at-rest:end -->

Not sealed in the shard files:

- the keys of all rows, sealed tables included: names of graphs, tenants and nodes, ids and numbers;
- the write journal and its outbox (the tables `ledger_*` and `mutation_*`). **An entry of the journal
  holds the content of the write**, so the properties of a node are readable there, also after the node
  was changed or deleted, for as long as the entry is kept;
- the values of these tables. The payload of a command in `raft_log` is sealed with a key made from
  `GRAPH_SERVICE_AUTH_SECRET`, not with this one. In `work_item_transitions` the history is sealed and
  the index of the open items is not:

<!-- at-rest:unsealed -->
`audit_chain`, `audit_requests`, `provenance_anchor_members`, `observer_events`, `graph_meta`,
`graph_creator`, `write_days`, `matviews`, `plan_matviews`, `matview_operator_state`,
`work_item_command_sequence`, `work_item_transitions`, `resource_reservation_tenant_index`,
`resource_reservation_attempts`, `resource_exclusivity`, `resource_concurrency`,
`resource_anti_affinity`, `development_lane_tenant_index`, `development_lane_lane_index`,
`development_lane_repository_branch_index`, `development_lane_worktree_index`,
`development_lane_work_item_index`, `development_lane_pressure_index`, `raft_log`, `raft_meta`,
`xshard_decision`, `series_chunks`, `series_meta`, `series_projection_state`, `encryption_canary`,
`storage_scrub_cursor`.
<!-- at-rest:end -->

Not sealed at all, every other store in the data directory: files and S3 objects, time series, SQL
tables, key-value entries, jobs, statecharts, schedules, the agent library with its decision records,
branches, the catalog, identity records and roles, administrative writes, the files of the full-text
and vector indexes, graphs moved to the cold store, and the files of a running import. Passwords are
stored as hashes, and the secrets of a second factor are sealed on their own. Answers kept for repeated
questions live in memory only; the answer of a write is part of the journal. A backup bundle holds the
same data in the same form.

### What a deleted and a cleared graph leave behind

`DeleteGraph` removes every row the graph owns, in one transaction with its catalog row. The audit
record stays: the hash chain of a graph name continues over a deletion, so a new graph of the same
name appends to the chain of the old one. Reading it needs the audit right and access to the graph
of that name, and each reader sees only the lines of their own tenant.

Grants go with the graph. `DeleteGraph` first removes every right that names it: role grants, the
exact-graph roles, policy rules and ownership records of the identity store, and live elevations.
Each removal is in the identity audit trail. If the delete then fails, the answer says that the graph
still exists with its grants removed: delete again or grant again.

A graph deleted before 3.3.6 left its grants behind, and no call lists the grants whose graph is
gone. Remove them before you create a new graph with the same name. This lists and removes the grants
of one name, with the Python client of an administrator:

```python
for grant in client.rbac.list()["grants"]:
    if grant["resource"] == {"Graph": "<graph>"}:
        print(grant, client.rbac.remove_grant(**grant))
```

`ClearGraph` empties a graph that goes on existing. It removes nodes, edges and the state derived
from them, and keeps these tables: `audit_chain`, `audit_requests`, `change_blobs`, `change_cursors`, `change_envelopes`, `change_evidence`, `change_features`, `change_lineage`, `change_policies`, `content_versions`, `graph_creator`, `observer_events`, `provenance_anchor_members`, `work_item_admitted_requests`, `work_item_current_plans`, `work_item_effect_receipts`, `work_item_run_checkpoints`, `work_item_transitions`, `write_days`.

### Encryption key lifecycle (NE-028 / BUG-248)

Each encrypted shard stores an AEAD-sealed canary whose plaintext binds the configured
key identity and version, plus a non-secret copy of that reference.  Startup checks
both before the redb writer thread or any listener is admitted.  The old
single-secret configuration remains compatible as `legacy@1`; new deployments should
set `MEDULLA_ENCRYPTION_KEY_ID` and
`MEDULLA_ENCRYPTION_KEY_VERSION` from the KMS record.

Startup fails closed in BOTH directions, before the writer thread or any listener is
admitted (BUG-PE-055):

- **A populated PLAINTEXT store handed a key is refused.** Enabling encryption-at-rest
  on a store that already holds durable rows is a destructive-read operation, not a
  config toggle -- every pre-existing value will fail to unseal. Use the
  re-encryption ceremony below into a fresh persist dir, or unset the key.
- **An ENCRYPTED store opened with no key is refused**, in either case of
  `MEDULLA_ENCRYPTION_REQUIRED`. A missing key for a sealed store is not a
  rollout-posture choice; it used to open cleanly and then fail one read at a time.
- Establishing a NEW key binding (only possible on an empty store) logs at WARN, not
  INFO, naming `MEDULLA_ENCRYPTION_KEY`. If the operator expected the store to already
  hold data, that warning means it is not the store the operator meant.

**Where the key lives matters as much as the store.** If the key material is minted
under an ephemeral location (a container `emptyDir`) while the persist dir is durable,
every restart presents a different key to the same store. With the refusals above that
now surfaces as a hard, named startup failure instead of silent damage -- but the fix
is to source the key from the KMS/secret reference, not from a per-process file.

The key reference is a pin, not a secret.  A changed ID/version is deliberately a
rotation boundary: the engine refuses to open with a bounded diagnostic and never
auto-rekeys a live store.  This prevents a crash halfway through a rewrite from
leaving a mixture that is unreadable after restart.  Do not remove or overwrite the
old key until the replacement store has been independently opened, read-checked,
backed up, and the rollback window has expired.

Safe rotation ceremony:

1. Keep the engine on the current key reference and take an online backup.  Retain
   the immutable bundle and its manifest; the manifest records only the key ID and
   version, never key material.
2. Stop writes and build a fresh destination persist directory.  Run the approved
   offline re-encryption/export procedure for the deployment, reading the source
   with the old key and writing every durable value through the normal authoritative
   commit path under a new key and incremented version.  Raw `migrate-shards` and
   `restore` are **verbatim** operations and therefore do not rotate ciphertext.
3. Open the destination with the new `MEDULLA_ENCRYPTION_KEY`, matching ID,
   and matching version.  Check representative graph reads, audit verification,
   mutation replay/outbox state, and a fresh backup before switching the service
   path.  Keep the old source and key available until this verification passes.
4. Atomically switch the deployment to the checked destination.  If any startup
   or read check fails, stop the destination and roll back to the old path/key;
   never change the canary by hand and never suppress the mismatch error.

DR rules:

- Online backups copy encrypted values and key-binding metadata byte-for-byte, so
  they can be captured without the key but can only be opened with the matching
  key reference and material.
- Restore with a configured key refuses a manifest whose key ID/version differs or
  is absent.  Restoring without a key is allowed only as a staged offline copy; the
  engine must still receive the original key before serving encrypted data.
- A different shard count preserves the same binding on every destination shard;
  a shard migration is not a re-encryption operation.  A replay of
  archived commits starts only after the key reference check succeeds.
- Diagnostics expose environment variable names and bounded key IDs/versions only;
  raw secrets, ciphertext, graph content, and host paths are never logged or put in
  manifests.

`security` is part of the one main build (and therefore the `cluster` layer) and
is mandatory for any served binary. Startup fails if it is absent.

## 7. Enabling each modality (feature ⇒ what lights up)

| Want | Build with | Then set |
|------|-----------|----------|
| SQL (in-engine) | `query` | — (native `Method::Sql`) |
| Postgres clients (+ pg_catalog / AGE / pgvector / Timescale / ParadeDB `MEDULLA-KG.query.route-create-view-create`/`114`/`116`/`117`/`119`) | `pgwire` | `MEDULLA_PGWIRE_ADDR` |
| MySQL / MSSQL / SQLite clients | `mysql-wire` / `mssql-wire` / `sqlite-wire` | the matching `*_ADDR` |
| Bolt (Neo4j drivers) `MEDULLA-KG.query.bolt-wire-protocol` | `bolt-wire` (impl `cypher`) | `MEDULLA_BOLT_ADDR` |
| Redis clients (RESP2/3) `MEDULLA-KG.ontology.resp2-resp3-codec-round` | `redis-wire` (impl `kv`) | `MEDULLA_REDIS_ADDR` |
| Cypher | `cypher` (in the main build) | — / Bolt for remote drivers |
| GraphQL (+ Apollo Federation / hardening `MEDULLA-295`/`296`) | `graphql` | — / loopback `MEDULLA_GRAPHQL_ADDR` for authenticated SSE; current eg2 header + request id required, remote access through a same-host TLS proxy only |
| SPARQL / RDF / OWL (+ JSON-LD/TriG/RDF-XML/ShEx/ICV/GSP `MEDULLA-KG.compute.concept-2`..`137`/`146`) | `sparql` / `owl` / `shex` (in the main build) | `MEDULLA_SPARQL_ADDR` for HTTP |
| GeoSPARQL / spatial (+ RCC8/Egenhofer `MEDULLA-KG.ontology.concept-7`/`261`) | `geosparql` / `geo` | — |
| GIS / logistics (CRS/R-tree/tiles/routing/map-tasks `MEDULLA-KG.domains.coordinate-reference-system`..`267`) | `geo` | — |
| Vector ANN (+ exact/flat recall harness `MEDULLA-KG.query.concept-5`) | `ann` (in the main build) | — |
| Time-series | `tsdb` | — |
| Blob / CAS | `blob` (+ `blob-s3` for S3/MinIO) | `MEDULLA_BLOB_*` |
| S3-compatible object store (serve) `MEDULLA-KG.ontology.object-put-get-head` | `s3-api` (impl `blob`+`kv`) | `MEDULLA_S3_ADDR` |
| Key-value | `kv` | — |
| Full-text (+ ParadeDB BM25 `MEDULLA-KG.query.paradedb-bm25`) | `text` | — |
| Message broker (queues/exchanges/streams/DLQ/TTL `MEDULLA-275`..`284`) | `broker` | `Method::*` broker ops |
| Message broker wires (AMQP / MQTT / STOMP) `MEDULLA-275`/`281`/`282` | `amqp-wire` / `mqtt-wire` / `stomp-wire` (impl `broker`) | `MEDULLA_{AMQP,MQTT,STOMP}_ADDR` |
| Observability (logs / PromQL / traces / VRL `MEDULLA-163`/`165`/`172`) | `obs` / `promql` / `traces` | `MEDULLA_OBS_ADDR` |
| Natural-language query `MEDULLA-078`/`080` | `nl-query` | `MEDULLA_NL_ENDPOINT` / `…_NL_MODEL` / `…_NL_API_KEY_ENV` (served on `/nl`) |
| Agent memory (summary tier / consolidation / LeanRAG `MEDULLA-195`/`220`..`222`) | (core / `ann`) | `Method::*` memory ops |
| LLM KV-cache server (vLLM/LMCache share) `MEDULLA-185`..`187` | `kvcache-server` | `MEDULLA_KVCACHE_ADDR` (+ `…_KVCACHE_TOKEN`) |
| WASM UDF | `wasm-udf` | — (`RegisterUdf`/`RunUdf`) |
| Federation (remote / HTTP / external SQL) | `federation` / `federation-sql` | per-source spec |
| Super-cluster federated search `MEDULLA-KG.ontology.federation-client` | `federation-search` | `MEDULLA_FEDERATED_ADDR` (+ `…_FEDERATION_PEERS` / `…_FEDERATION_ALLOW`) |
| Clustering / HA (not startable in this version) | `raft` (in `cluster`) | `MEDULLA_RAFT_NODE_ID` + `…_RAFT_PEERS` + `…_RAFT_AUTH_SECRET_FILE` (+ `…_RAFT_BIND_ADDR`) |

## 8. Observability of the engine itself

- **Metrics**: `--metrics-addr` exposes Prometheus counters/gauges (request/latency/in-flight,
  per-graph gauges). Scrape it. It has no login and carries graph names: bind it to an address that only
  your monitoring reaches.
- **Tracing/spans**: `otel` + `MEDULLA_OTLP_ENDPOINT` exports the engine's existing
  `tracing` spans over OTLP (additive; installs only when both are set).
- **Slow queries**: `MEDULLA_SLOW_QUERY_MS`.

### Work that a consumer set aside

Some work runs after a commit: a consumer of the engine takes it from the outbox of the graph. Work that
is refused for good is set aside, so that the work behind it runs. Nothing is lost: it stays among the
dead letters of the consumer until an operator delivers it again.

| What to look at | Where |
|---|---|
| How many | `medulla_outbox_dead_lettered_total{consumer, topic, cause}`; `dead_lettered` in the answer of `MutationOutbox` with `op: status` |
| Which | `MutationOutbox` with `op: dead_letters`: position, topic, attempts and the digest of the payload, never the payload |
| Why | one log line for each item, with `code`, `graph`, `consumer`, `batch_id` and the text; the batch id is the one of the position |

The three operations `status`, `dead_letters` and `rewind` need the scope `admin:outbox` and name the outbox
with `target: {target: graph, graph: <name>}` and the consumer. The enrichment of a repository index has the
consumer `repository-enrich-code-v1`, the one under a configured policy `repository-enrichment-v1`.

The `cause` tells what happened:

- `domain_refused`: refused for good, for example because the person has no right to the graph any more.
- `exhausted`: a fault did not pass in sixteen attempts. The pauses between them grow from half a second to one
  minute, so they last about nine minutes. Each failed attempt has its own line with the error.
- `tenant_not_served`: with sign-in, the enrichment under a policy serves the one tenant of the engine. An index that
  another tenant committed before sign-in was switched on is not enriched. There is nothing to repair, so no alarm
  is needed.

To deliver it again, remove the cause first, for example give the person the right to the graph back. Then
send `op: rewind` with `to: {to: at, position: <the position of the dead letter>}`. The consumer takes that row
and every later one again, also those that it has already done; done work is recognised and not done twice.

### Enrichment of repository indexes

The settings `MEDULLA_REPOSITORY_ENRICHMENT_*` ([list](../deployment.md)) allow the enrichment under a policy. The
server reads them once when it starts. A changed setting takes effect with the next start and applies to the indexes
that are committed after it: an index that was committed before keeps the policy, the model and the budget it was
committed with.

Removing the settings and starting again therefore stops new work only. To stop work that is queued already, cancel
it: list the items of the tenant with `ListWorkItems` and send `CancelWorkItem` for each. Only the submitter or an
administrator may cancel. An item that a worker holds is not taken away from it: it ends with the result or with the
lease of the worker.

!!! note "Deferred — admin console UI (🗺)"
    Tenant / shard / RBAC / backup administration is fully driveable over the **APIs + CLI** today
    (`Method::Backup`/`Restore`, the RBAC admin surface, `GroupRouter` resharding). A browser **admin
    console** over those APIs is designed but not built. See the [forward roadmap](../roadmap.md).

---

**See also:** [Capabilities matrix](../capabilities.md) · [Deployment (database)](../deployment.md) ·
[Cost Model & Capacity](../cost_model.md) · [Cluster Deployment](../architecture/cluster_deployment.md) ·
[Observability](../interfaces/observability.md).

---
*CONCEPT:MEDULLA-KG.ontology.comprehensive-interface-operations-documentation — complete interface + operations documentation.*
