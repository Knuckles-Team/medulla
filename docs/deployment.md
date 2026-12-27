# Deploying Medulla as a database

Medulla is a **durable, Rust-native graph database engine**. It is a hard base
dependency of `meristem`, so every Meristem install carries the one supported
`medulla[full]` artifact. A local Arbora process can autostart and supervise that
artifact over a private UDS socket, or it can connect to a **standalone, centralized database
container** shared across multiple agents. This guide covers the standalone deployment: container
recipes, connection configuration, the configuration surface, and the database architecture.

> **Managed local process vs centralized service.** The `meristem[mcp]` extra adds the
> MCP serving surface on top of the same mandatory full engine; `meristem[agent-runtime]`
> also adds model orchestration. Neither extra selects or owns a different engine
> build. Run the standalone server (below) when the operator wants **one knowledge graph shared by
> multiple agents**, durable separately from any agent process.

---

## One build + two opt-in layers (cargo feature flags)

> This section is the **build-recipe** view. For the conceptual **feature-composition
> map** (what the main build contains and the two opt-in layers) see
> [One build, opt-in layers](architecture/tiers.md).

There is **one build** (CONCEPT:MEDULLA-KG.sharding.deployment-tiers): `cargo build` (== `--features full`) is the
full-featured engine — all MAIN features that compile without an external GPU/robotics
toolchain. The **release Docker image installs the published main wheel via `uv`** (no
cargo compile — see [`docker/Dockerfile`](https://github.com/Knuckles-Team/medulla/blob/main/docker/Dockerfile)). Two opt-in layers stack on top, built explicitly
from source (they are NOT published wheels):

| Build | `--features` | Adds on top of the main build | Use when |
|-------|--------------|-------------------------------|----------|
| **main** (default wheel) | *(none)* / `full,ast-extended` | — the full single-node DB: query/DataFusion + cypher + graphql + redb + ann + tsdb + blob + kv + text + sparql/rdf/owl/owl-plan + streaming + wasm-udf + security + federation + the whole wire family (**pgwire**/mysql/mssql/sqlite/bolt/redis/amqp/mqtt/stomp) + obs + result-cache + cold-tier + cost | Any single-node deployment, Pi 4+ to workstation |
| **cluster** | `cluster,ast-extended` | **Raft replication** + `compute-dist` (distributed Pregel + cross-shard 2PC) + `nonblocking` commit | Development of the replication; the server does not start a cluster in this version |
| **full-extras** | `full-extras,ast-extended` | real **CUDA** backends + **ROS2** bridge/DDS | GPU / robotics hosts |

The main build includes `redb`, so the **persist dir is the authoritative source of
truth** and a committed write survives `kill -9` (commit-before-ack). It targets
**Raspberry Pi 4+** (not Pi 3).

### Size-optimized build (`release-tiny` profile)

For a smaller binary, build with the size-optimized `release-tiny` cargo profile (in the
workspace `Cargo.toml`). It inherits `release` but uses `opt-level = "z"`, fat LTO, one
codegen unit, `strip = true`, and `panic = "unwind"`. Unwind is kept deliberately: this is
a DB, so a panic stays recoverable instead of aborting the process. The default `release`
profile keeps its defaults, so normal builds are unaffected.

```bash
# the main build, smallest binary
cargo build --profile release-tiny
```

Because the CI matrix cross-builds the wheel per platform/arch (`.github/workflows/release-build.yml`),
the target host pulls a prebuilt wheel and **never compiles** — the C-dep / long LTO build
is a build-host concern only.

### Wheel packaging recipes (prebuilt, no target-side compile)

`maturin` forwards `--profile` to cargo. `--no-default-features` keeps the selected layer
as the exact feature set (so the `[tool.maturin]` default is not unioned on top).

```bash
# THE published wheel — the one main build
maturin build --release

# cluster layer wheel (built from source, not published to PyPI)
maturin build --release --no-default-features --features cluster,ast-extended

# GPU/robotics layer wheel (built from source, not published to PyPI)
maturin build --release --no-default-features --features full-extras,ast-extended
```

The CI `wheels` job reads the exact compiler version from the tracked
`rust-toolchain.toml`, derives `SOURCE_DATE_EPOCH` from the source revision, and keeps
native work serial. For every platform it builds the full server and numeric component
twice from clean Cargo state into independent output roots, folds and normalizes both
wheels, privacy-audits every member, and requires matching SHA-256 digests before staging
the sole publish candidate. Publication remains restricted to an authorized release tag.
`cluster` and `full-extras` are source-built feature layers and are not additional
published wheel variants.

---

## Single-node (durable, recommended start)

### Docker Compose

```bash
export GRAPH_SERVICE_AUTH_SECRET="$(openssl rand -hex 32)"
export MEDULLA_ENCRYPTION_KEY="$(openssl rand -hex 32)"   # keep it: without it the data can not be read
: "${MEDULLA_SIGNER_KEYS_JSON:?load from a secret provider}"
: "${TLS_CERT_FILE:?required}"
: "${TLS_KEY_FILE:?required}"
export MEDULLA_AUDIENCE=medulla
export MEDULLA_TENANT=tenant:default
export MEDULLA_POLICY_VERSION=policy:initial
docker compose -f docker/compose.yml up -d server
```

The bundled [`docker/compose.yml`](https://github.com/Knuckles-Team/medulla/blob/main/docker/compose.yml)
builds the image, exposes TLS native RPC, and persists to the named volume
`medulla-data`. Auxiliary listeners remain loopback-only inside the deployment.

### Plain `docker run`

`CONTAINER_DATA_DIR` is the durable data directory inside the container;
`TLS_CERT_FILE`/`TLS_KEY_FILE` are host paths to a PEM certificate and private
key that get bind-mounted in for TLS termination, for example:

```bash
export CONTAINER_DATA_DIR=/var/lib/medulla TLS_CERT_FILE=./certs/server.crt TLS_KEY_FILE=./certs/server.key
```

```bash
: "${CONTAINER_DATA_DIR:?set to the image data directory}"
: "${TLS_CERT_FILE:?set to a host PEM certificate file}"
: "${TLS_KEY_FILE:?set to a host PEM private key file}"
docker volume create medulla-data
docker run -d --name medulla \
  -e GRAPH_SERVICE_AUTH_SECRET \
  -e MEDULLA_AUDIENCE=medulla \
  -e MEDULLA_TENANT=tenant:default \
  -e MEDULLA_POLICY_VERSION=policy:initial \
  -e MEDULLA_SIGNER_KEYS_JSON \
  -e GRAPH_SERVICE_PERSIST_DIR="${CONTAINER_DATA_DIR}" \
  -e GRAPH_SERVICE_TCP_ADDR=0.0.0.0:9100 \
  -e GRAPH_SERVICE_TLS_CERT=/run/secrets/server.crt \
  -e GRAPH_SERVICE_TLS_KEY=/run/secrets/server.key \
  -p 9100:9100 \
  --mount type=bind,src="${TLS_CERT_FILE}",dst=/run/secrets/server.crt,readonly \
  --mount type=bind,src="${TLS_KEY_FILE}",dst=/run/secrets/server.key,readonly \
  -v medulla-data:"${CONTAINER_DATA_DIR}" \
  <registry>/medulla:<tag>
```

> Load `GRAPH_SERVICE_AUTH_SECRET` and `MEDULLA_SIGNER_KEYS_JSON` from a
> runtime secret provider. The served binary requires `security`, accepts only
> `eg2.` envelopes, and refuses to start without its audience, tenant, policy
> revision, signer registry, and durable replay store. Routable native TCP requires
> TLS/mTLS. Auxiliary listeners are loopback-only; use a co-located authenticated
> TLS gateway instead of binding them to a routable interface.

---

## High availability (Raft, `cluster` feature)

> **This version runs as one server.** With any `MEDULLA_RAFT_*` setting the server stops at
> the start and names the setting. The settings below describe the design and
> cannot be used yet.

The `cluster` feature is designed to replicate the authoritative redb store across nodes via in-engine openraft.
This is a `DESIGNED`/staged example, not evidence of a live cutover or 1M
certification; use the [cluster runbook](architecture/cluster_deployment.md)
for backup, artifact, and verification gates.
Run one container per node with a matching node id and the shared peer list:

```bash
: "${CONTAINER_DATA_DIR:?set to the image data directory}"
: "${MEDULLA_SIGNER_KEYS_JSON:?load from a secret provider}"
: "${TLS_CERT_FILE:?required}"
: "${TLS_KEY_FILE:?required}"
: "${RAFT_AUTH_SECRET_FILE:?required}"
SECRET="$(openssl rand -hex 32)"
docker run -d --name medulla-node-1 \
  -e GRAPH_SERVICE_AUTH_SECRET="$SECRET" \
  -e MEDULLA_AUDIENCE=medulla \
  -e MEDULLA_TENANT=tenant:default \
  -e MEDULLA_POLICY_VERSION=policy:initial \
  -e MEDULLA_SIGNER_KEYS_JSON \
  -e GRAPH_SERVICE_TCP_ADDR=0.0.0.0:9100 \
  -e GRAPH_SERVICE_TLS_CERT=/run/secrets/server.crt \
  -e GRAPH_SERVICE_TLS_KEY=/run/secrets/server.key \
  -e MEDULLA_RAFT_NODE_ID=1 \
  -e MEDULLA_RAFT_PEERS="1@medulla-node-1:9200,2@medulla-node-2:9200,3@medulla-node-3:9200" \
  -e MEDULLA_ADVERTISED_CLIENT_ADDR="${NODE_1_CLIENT_ADDR:?set the runtime-reachable client address}" \
  -e MEDULLA_RAFT_AUTH_SECRET_FILE=/run/secrets/raft-auth \
  -e GRAPH_SERVICE_PERSIST_DIR="${CONTAINER_DATA_DIR}" \
  --mount type=bind,src="$RAFT_AUTH_SECRET_FILE",dst=/run/secrets/raft-auth,readonly \
  --mount type=bind,src="${TLS_CERT_FILE}",dst=/run/secrets/server.crt,readonly \
  --mount type=bind,src="${TLS_KEY_FILE}",dst=/run/secrets/server.key,readonly \
  -p 9100:9100 \
  -v medulla-data-1:"${CONTAINER_DATA_DIR}" \
  <registry>/medulla:<tag>
# repeat for medulla-node-2 (NODE_ID=2) and medulla-node-3 (NODE_ID=3)
```

`RAFT_AUTH_SECRET_FILE` must reference the same operator-provisioned random secret
(at least 32 bytes) on every member and must be service-account-only (`0600` on
Unix). Raft authenticates peer ids during a nonce handshake and encrypts every frame;
multi-member or non-loopback startup fails closed without this key. The inline
`MEDULLA_RAFT_AUTH_SECRET` alternative is supported but exposes the key to
process-environment inspection and is not recommended.

---

## Connecting an agent

Local native clients use the per-platform **UDS**; remote native clients use
verified **TLS** (`9100`). Meristem and Arbora select topology only from
`GRAPH_SERVICE_ENDPOINTS` and resolve authentication and trust through named
AgentConfig references. The native Medulla client instead receives
`socket_path` or `tcp_addr` explicitly; the listener variables in the
configuration table below are server settings, not Meristem topology
selectors.

```bash
# Arbora / Meristem topology (remote or local URI list)
: "${GRAPH_SERVICE_ENDPOINTS:?set canonical service endpoints}"
# Select named authentication and TLS profiles in AgentConfig. Secrets and
# certificate paths are resolved from references at runtime, not embedded here.

# A direct native client passes socket_path=... or tcp_addr=... explicitly.
```

```python
from medulla import MedullaClient
import asyncio


async def main():
    context = {
        "principal": "service:client",
        "tenant": "tenant:default",
        "audience": "medulla",
        "agent_id": "service:client",
        "roles": ["graph-client"],
        "scopes": ["kg:read", "kg:write"],
        "policy_version": "policy:initial",
        "delegation": [],
    }
    client = await MedullaClient.connect(verified_context=context)
    await client.nodes.add("node:example", {"type": "Entity"})
    print(await client.nodes.has("node:example"))
    await client.close()


asyncio.run(main())
```

---

## Configuration reference

| Argument | Env var | Default | Description |
|----------|---------|---------|-------------|
| `--socket-path` | `GRAPH_SERVICE_SOCKET` | platform runtime socket | UDS socket path (local clients) |
| `--socket-mode` | `GRAPH_SERVICE_SOCKET_MODE` | `0600` | Octal mode applied to the UDS socket after bind; refused at startup if malformed or if it will grant world ("other") access |
| `--tcp-addr` | `GRAPH_SERVICE_TCP_ADDR` | loopback | Native TCP/TLS RPC listener |
| `--tcp-tls-cert` / `--tcp-tls-key` | `GRAPH_SERVICE_TLS_CERT` / `GRAPH_SERVICE_TLS_KEY` | — | PEM server identity; required together for routable native TCP |
| `--tcp-tls-client-ca` | `GRAPH_SERVICE_TLS_CLIENT_CA` | — | Optional CA bundle that enables required client certificates |
| — | `MEDULLA_PGWIRE_AUTH` | `scram` | Mandatory SCRAM; any other value or missing key material fails startup |
| — | `MEDULLA_MYSQL_AUTH` | `native` | Mandatory native-password proof; any other value or missing key material fails startup |
| — | Bolt auth token | `epistemic` | Fresh hex-MessagePack `Health` request carrying the current `eg2.` envelope; its signed graph/tenant/audience/policy/scopes become the session authority |
| — | MSSQL/AMQP/MQTT/STOMP protocol auth | fixed HMAC derivation | Mandatory domain-separated credential proof from `GRAPH_SERVICE_AUTH_SECRET`; missing key material fails startup |
| `--auth-secret` | `GRAPH_SERVICE_AUTH_SECRET` | — (**required**) | Non-empty HMAC-SHA256 secret for `eg2.` envelopes. Changing it hides every media record stored before (see `architecture/modality_serving.md`). |
| — | `MEDULLA_ENCRYPTION_KEY` | unset (plaintext values) | ChaCha20-Poly1305 key material for the values of the graph tables. It does not cover the write journal, names and other store files ([what the key covers](operations/runbook.md#what-the-encryption-key-covers)), so keep the data directory on an encrypted disk as well. Keep the key in the deployment secret/KMS boundary and never log or persist it |
| — | `MEDULLA_ENCRYPTION_KEY_ID` | `legacy` | Stable, non-secret KMS object identifier pinned into encrypted shards and backup manifests |
| — | `MEDULLA_ENCRYPTION_KEY_VERSION` | `1` | Stable, non-secret key version pinned into encrypted shards and backup manifests; changing ID/version requires an offline re-encryption rotation |
| — | `MEDULLA_ENCRYPTION_REQUIRED` | `warn` | Missing-key posture: `off`, `warn`, or `on`; `on` refuses startup before durable writer/listener admission |
| — | `MEDULLA_REQUIRE_OIDC` | unset ⇒ **required** (secure by default since 2026-07-22) | MANDATORY-OIDC posture. Unset/unrecognized ⇒ every request must carry a verified OIDC bearer token bound to its `principal`/`tenant`, and the server refuses to **start** if no OIDC issuer is configured. Explicit, deliberate opt-out for local/dev only: `false`/`0`/`no`/`off` restores pre-2026-07-22 HMAC-only-permitted behavior. See [Migrating to OIDC-required](#migrating-to-oidc-required) below. |
| — | `MEDULLA_OIDC_JWT_ISSUER` (falls back to `OIDC_ISSUER`) | — (required when `MEDULLA_REQUIRE_OIDC` is not explicitly opted out) | Keycloak realm issuer URL, e.g. `https://keycloak.example/realms/eg` |
| — | `MEDULLA_OIDC_JWT_AUDIENCE` (falls back to `OIDC_AUDIENCE`) | — (required alongside the issuer) | Expected `aud` claim — the Keycloak client id/audience minted for `medulla` |
| — | `MEDULLA_OIDC_ROLE_CLIENTS` | the client named like the audience | The clients of the identity provider whose roles (`resource_access`) count, separated by commas. Roles of any other client are ignored. Realm roles always count. Set it when the client that holds the roles is not named like the audience |
| — | `MEDULLA_OIDC_JWKS_URL` | — (required alongside the issuer, no fallback) | Keycloak realm JWKS endpoint, e.g. `https://keycloak.example/realms/eg/protocol/openid-connect/certs` |
| — | `MEDULLA_AUDIENCE` | — (**required**) | Exact audience accepted by request verification |
| — | `MEDULLA_TENANT` | — (**required**) | Exact tenant accepted by request verification |
| — | `MEDULLA_POLICY_VERSION` | — (**required**) | Exact authorization-policy revision accepted by request verification |
| — | `MEDULLA_SIGNER_KEYS_JSON` | — (**required**) | Runtime secret map of trusted operation signer ids to HMAC keys |
| — | `MEDULLA_CONTROL_LEASE_KIND_POLICY_JSON` | unset (no principal restricted) | Per-principal control-lease kind allowlist, `{"<agent_id>": ["<kind>", ...]}`. A named principal may issue or transition only the listed kinds; unnamed principals are unaffected. Malformed JSON refuses every control-lease write. See [request authority](architecture/request_authority.md#control-lease-kind-allowlist). |
| — | `MEDULLA_REPOSITORY_ENRICHMENT_POLICY_DIGEST` | unset (no enrichment under a policy) | SHA-256, as 64 hexadecimal digits, of the policy under which the units of a committed repository index are enriched. It takes this setting, the model digest, the budget and the unit cost together; a part of them, or an invalid value, refuses every index with the reason. All `MEDULLA_REPOSITORY_ENRICHMENT_*` settings are read once at the start. See [the runbook](operations/runbook.md#enrichment-of-repository-indexes) |
| — | `MEDULLA_REPOSITORY_ENRICHMENT_MODEL_DIGEST` | unset | SHA-256, as 64 hexadecimal digits, of the model that may be used |
| — | `MEDULLA_REPOSITORY_ENRICHMENT_BUDGET_UNITS` | unset | Units of compute one source starts with; above 0 |
| — | `MEDULLA_REPOSITORY_ENRICHMENT_UNIT_COST` | unset | What one unit of content costs; above 0 and at most the budget |
| — | `MEDULLA_REPOSITORY_ENRICHMENT_MAX_BUDGET_UNITS` | the budget | Units one source may reach with its top-ups; at least the budget |
| — | `MEDULLA_BACKUP_ROOT` | unset (RPC disabled) | Private operator-owned root for logical-name online backup/restore RPCs |
| — | `MEDULLA_SQLITE_TRANSFER_ROOT` | unset (RPC disabled) | Private operator-owned root for logical `.db` import/export names |
| — | `MEDULLA_SQLITE_MAX_BYTES` / `MEDULLA_SQLITE_MAX_ROWS` | 256 MiB / 1,000,000 | SQLite transfer resource ceilings |
| `--persist-dir` | `GRAPH_SERVICE_PERSIST_DIR` | image data volume | Mandatory durable redb store and replay ledger |
| `--metrics-addr` | `GRAPH_SERVICE_METRICS_ADDR` | `127.0.0.1:9101` (image) | Prometheus `/metrics` listener |
| — | `MEDULLA_RAFT_NODE_ID` | — | Raft node id (`cluster`); this version refuses to start with it or with any other `MEDULLA_RAFT_*` setting |
| — | `MEDULLA_RAFT_PEERS` | — | `id@host:port` peer list (`cluster`) |
| — | `MEDULLA_RAFT_AUTH_SECRET_FILE` | — (**required outside one-member loopback**) | Runtime file reference for the shared Raft transport key; inline `…_RAFT_AUTH_SECRET` is the less-private alternative |

Ports: **9100** RPC (clients), **9101** Prometheus metrics. Mount a
deployment-managed durable volume at the configured data directory.

### Direct plaintext protocol listener boundary

PGWire, MySQL, MSSQL TDS, Bolt, AMQP, MQTT and STOMP are plaintext protocol
backends, not production ingress stacks. They reject non-loopback binds
unconditionally. To serve remote clients, place an authenticated TLS/mTLS
sidecar or gateway in the same host/pod network
namespace and forward it to the loopback listener. The protocol's own cryptographic
login remains mandatory and binds the verified principal to engine ACLs; a
gateway-supplied principal string alone is never authority.

Authentication cannot be disabled on any of these listeners. Missing key material,
unknown auth values and self-asserted principals fail startup or
authentication in every profile. Fixed credential derivations are domain-separated:
`mssql:`, `amqp:`, `mqtt:` and `stomp:` plus the verified principal.

### Migrating to OIDC-required

Since 2026-07-22, `MEDULLA_REQUIRE_OIDC` defaults ON (unset ⇒ required — see
`crates/medulla-server-auth/src/auth.rs`'s `require_oidc()`). This closes the primary `eg2.` protocol's
Identity boundary seam: previously, the HMAC envelope alone (`GRAPH_SERVICE_AUTH_SECRET`)
was enough to claim ANY principal/tenant/roles/scopes; OIDC verification was real but
opt-in. Today, absent explicit configuration, **the server refuses to start** rather than
silently accept HMAC-only identity — the same fail-closed posture as the mandatory
`GRAPH_SERVICE_AUTH_SECRET` gate.

A deployment upgrading past this point needs exactly one of:

1. **Configure OIDC** (recommended for every non-trivial deployment) — set all three:
   - `MEDULLA_OIDC_JWT_ISSUER` (or the shared `OIDC_ISSUER`) — the realm issuer URL
   - `MEDULLA_OIDC_JWT_AUDIENCE` (or the shared `OIDC_AUDIENCE`) — the expected `aud`
   - `MEDULLA_OIDC_JWKS_URL` — the realm JWKS endpoint (no shared fallback)

   Every client must then present a real `oidc_token` (a bearer token from that issuer) inside
   its `eg2.` envelope whose verified `sub`/tenant/roles/scopes match what it self-asserts.
   Homelab deployments point these at **Keycloak** — see the Keycloak-specific note below.

2. **Explicit local/dev opt-out** — set `MEDULLA_REQUIRE_OIDC=false` (or `0`/`no`/`off`)
   to keep the pre-2026-07-22 HMAC-only-permitted posture. This must be a deliberate,
   documented choice per deployment; it is never the default.

**What breaks if neither is done:** the server prints
`MEDULLA_REQUIRE_OIDC requires OIDC identity binding ... but no usable OIDC verifier
is configured` and exits with status `1` before opening any listener — an immediate, loud
boot failure, not a degraded or partially-open service.

**Keycloak-side configuration this implies:** a confidential OIDC client registered for
`medulla` in the target realm, with:
- Client authentication ON (confidential client), so callers exchange credentials for a
  real access token — matches the existing SSO pattern the rest of the homelab already uses.
- The access token's issuer (`iss`) reachable at `MEDULLA_OIDC_JWT_ISSUER` and its
  audience (`aud`) matching `MEDULLA_OIDC_JWT_AUDIENCE` — in Keycloak terms, either
  the client id itself or a configured audience mapper/scope that stamps that value into `aud`.
  A token without `aud`, `iss` or `exp` is refused, on the native protocol and on every HTTP
  surface. The log line `identity token refused` names the reason and the expected audience, at
  most once a minute for each surface and reason. After a change of the provider's signing key the
  new key is fetched at the first token that names it, at most once in 10 seconds.
- For each surface: if its own key URL or issuer is set, its issuer and its audience must not be
  empty. Otherwise the server does not start, and the message names the setting.
- The realm's JWKS reachable (network-wise, from every `medulla` node) at
  `.../realms/<realm>/protocol/openid-connect/certs` — `MEDULLA_OIDC_JWKS_URL`.
  The engine fetches the keys again when a token names an unknown key, at most once in 10 seconds.
  Right after the realm changes its key, a request can be refused for this time; repeat it.
- Token claims carrying subject (`sub`), a tenant claim (`tenant_id`/`tenant`/`org_id`/`tid`/
  `org` — any one), and roles/scopes the caller's `eg2.` envelope self-asserts (via
  `realm_access.roles`, `resource_access.<client>.roles`, and `scope`/`scp`) — every caller
  (human SSO session or service account/client-credentials grant) must carry a **tenant**
  claim or its requests are rejected (`bind_verified_identity` treats an absent tenant claim
  as proof of nothing, not a wildcard).
- RS256/RS384/RS512 signing only (Keycloak's default) — this verifier explicitly rejects
  `none`/HMAC-signed tokens to prevent an algorithm-downgrade attack.

Nothing about this changes how Keycloak SSO works for humans; it only requires that the
`medulla` server itself, and every direct `eg2.`-protocol caller (meristem's
`GraphSession`, service accounts, CLI tooling), present a Keycloak-issued token instead of
relying on the shared HMAC secret alone.

---

## Database architecture

### Engine components

The engine is a Cargo workspace: a layered crate stack under one server process that opens the
RPC transports and owns the durable store.

```mermaid
flowchart TD
    subgraph Client["Client (any agent / meristem)"]
        PY[medulla.MedullaClient]
    end

    subgraph Server["medulla-server (single Rust process)"]
        T["Transport — length-prefixed MessagePack over UDS / TCP, HMAC-SHA256"]
        ADM["Admission control (try-acquire permits, sheds BUSY)"]
        CORE["GraphCore — petgraph StableDiGraph + node/edge property maps"]

        subgraph Query["Query surfaces"]
            CY[Cypher]
            SQL["medulla-query — DataFusion SQL"]
            PGW["pgwire — Postgres wire SQL"]
            ANN["medulla-ann — IVF-PQ vector ANN"]
            TS[medulla-tsdb]
            RDF[medulla-rdf]
            TXT[medulla-text]
        end

        subgraph Durability["Durability"]
            APPLY[canonical mutation applier]
            WC[write_coalescer.rs]
            REDB[(redb_store — authoritative on disk)]
            RAFT["raft — openraft replication, cluster feature"]
        end
    end

    PY -->|RPC| T --> ADM --> CORE
    CORE --> CY & SQL & PGW & ANN & TS & RDF & TXT
    CORE --> APPLY --> WC --> REDB
    REDB <--> RAFT

    subgraph Crates["Crate dependency stack"]
        direction LR
        EGT[medulla-types] --> EGC[medulla-core] --> EGCO[medulla-compute] --> EGTOP[medulla]
    end
```

### Deployment topologies

```mermaid
flowchart LR
    subgraph Single["Single-node"]
        A1[agent / MCP container] -->|TCP 9100| S1[("Medulla<br/>redb @ medulla-data")]
        GOS[arbora front-end] -->|UDS / TCP| S1
    end

    subgraph HA["Cluster (Raft HA), designed; not startable in this version"]
        A2[agents] --> N1[(medulla-node-1)]
        N1 <-->|raft :9200| N2[(medulla-node-2)]
        N2 <-->|raft :9200| N3[(medulla-node-3)]
        N1 <-->|raft :9200| N3
    end
```

### Write path & data model

Writes are durable **before** the client is acked (commit-before-ack); reads are served from RAM
A graph is in memory whole or not at all: it is opened on first use and leaves memory when idle or
when room is needed, and only while nobody uses it.

**Memory for large graphs.** `MEDULLA_MAX_NODES_PER_GRAPH` defaults to the number of nodes that fit
in half of the reserved memory, at an estimate of 2,048 bytes per node. It warns and does not limit:
a graph above it stays in memory whole while it is used, and can use up the memory of the machine or
container. The gauge `medulla_nodes_over_cap` counts the
nodes above the mark, and the server logs one warning. Plan for at least 2 GiB per million nodes,
more with long properties or vectors, and measure with `medulla_graph_memory_bytes`. When the gauge is
above 0, add memory or divide the data over several graphs.

```mermaid
flowchart LR
    W[Client write] --> APPLY[Canonical mutation applier]
    APPLY --> WC["Write coalescer<br/>group commit"]
    WC --> REDB[(redb authoritative store)]
    REDB -->|commit| ACK[ACK to client]
    REDB -.read-through.-> CACHE["In-RAM GraphCore<br/>whole graphs"]

    subgraph Model["Stored entities"]
        direction LR
        N["Node (id, JSON props, labels)"]
        E["Edge (src, dst, JSON props)"]
        IDX[Label / property indexes]
        TH["Thread / Message (chat persistence)"]
    end
    REDB --- Model
```

---

## Durability & backup

- The configured **persist dir** is the authoritative store — back it up
  by snapshotting the volume. A committed write survives `kill -9`. Before an engine starts on such a
  snapshot, run `store-upgrade rebind <data-dir> --snapshot --confirm`; see
  [the runbook](operations/runbook.md). A snapshot and a bundle are as confidential as the store.
- There is one copy of the store: this version runs as one server.

### Online backup / restore (CONCEPT:MEDULLA-KG.sharding.reshard-on-restore)

The redb tier takes a **consistent backup while the engine keeps serving** — no quiesce,
no downtime. Per shard it opens a `begin_read()` MVCC snapshot (CONCEPT:MEDULLA-KG.storage.snapshot-read-off-writer) and streams
every table **verbatim** into a portable *backup bundle*: a directory of canonical
`graph-<n>.redb` shard files plus a `MANIFEST.json` (format version, engine version, shard
count K, timestamp + label, row totals). Because the copy is byte-for-byte, encryption-at-rest
ciphertext of the graph shards and the tamper-evident MEDULLA-KG.sharding.row-level-security audit chain survive without the key and stay
verifiable. Cross-shard consistency rides commit-before-ack (CONCEPT:MEDULLA-KG.backend.authoritative-dispatch): any acked write
is already durably committed, so each per-shard snapshot is a self-consistent committed prefix.

Trigger it live over the wire (mirrors the MEDULLA-038 admin RPCs):

```jsonc
// Backup: stream a bundle to a directory.
{"method": {"Backup": {"destination": "scheduled-001", "label": "scheduled"}}}
// Restore: the running engine holds an exclusive lock on its live persist dir, so this
// STAGES the rebuilt copy in a sibling dir and returns only an opaque `stage_ref` plus
// aggregate counts. `target_shards` is required even when K is unchanged.
{"method": {"Restore": {"source": "scheduled-001", "target_shards": 1}}}
```

For an **in-place** restore, stop the engine and use the offline CLI (it can also re-shard on
restore — every graph re-routed by the same MEDULLA-KG.backend.sharded-k-way-durable `FNV-1a % K`):

```bash
# Restore at the bundle's own K (state K explicitly).
medulla-server restore --bundle "${BACKUP_BUNDLE:?}" --persist-dir "${GRAPH_SERVICE_PERSIST_DIR:?}" --shards 1
# Re-shard on restore.
medulla-server restore --bundle "${BACKUP_BUNDLE:?}" --persist-dir "${TARGET_PERSIST_DIR:?}" --shards 8
```

A restore brings back every row of the bundle as it was, including control leases that are
already decided, such as a consumed approval. The scope `admin:backup` stands for that: give it
only to operators who may bring back an earlier decision.

The bundle holds the files, the S3 objects, the time series and the statecharts too. The manifest and
the answers name what it does not hold, such as the analytics jobs. After a restore the engine is
held: it fires, delivers and hands out nothing until an administrator calls `ReleaseHold`. See
[the runbook](operations/runbook.md).

Both paths are redb-only; a non-redb build returns a clean "not available" error.

### Encryption key lifecycle (NE-028 / BUG-248)

An encrypted shard pins a stable, non-secret `key_id@key_version` beside its
AEAD-sealed canary. Startup verifies the binding before the writer thread or any
listener is admitted. The old one-variable configuration is upgraded as
`legacy@1`; new deployments should set both metadata variables to the KMS object
and version. A mismatch is a deliberate rotation boundary and fails closed.

Backups retain the encrypted values and the binding/canary metadata verbatim, and
`MANIFEST.json` records only the non-secret key reference. Raw `migrate-shards` and
`restore` preserve ciphertext; they do not rotate it. To rotate, retain an
immutable old-key backup, stop writes, use the deployment's approved offline
re-encryption/export process to write a fresh destination under the new key, open
and read-verify the destination, verify audit/replay state, take a fresh backup,
then atomically switch the service path. Keep the old source/key for rollback until
the verification window closes. Never edit the canary or delete the old key first.

If a configured key is present during restore, the bundle's key ID/version must
match; an absent or different reference is rejected before importing any shard.
Restoring without a key is permitted only as a staged offline copy and it must be
opened later with the original key material before serving encrypted data.

The key seals the values of the graph shards. File content, S3 objects, time series, statecharts,
key-value entries and identity records are not encrypted by the engine, neither in the data directory nor
in a bundle.

### Recovery to an earlier point

A restore brings back the state of the backup bundle. The published packages and images do not
archive the commits after a bundle, so nothing later than the newest bundle can be restored: the time
between two backups is the most that a loss of the store costs. Back up as often as that allows.

A build with the `object-store` feature archives committed batches to the object store that
`MEDULLA_ARCHIVE_BACKEND` names, and its `restore` command goes on from the bundle to a named commit or
time with `--to-seq` or `--to-time`. A build without the feature refuses to start when the variable is
set.

## Observability

With `--metrics-addr` set (default `127.0.0.1:9101` in the image), the server exposes
Prometheus text-format metrics — request counts/latency, in-flight permits, `BUSY` rejections,
per-graph node/edge gauges, and auth/ACL failures. See
[service_mode.md](service_mode.md#prometheus-metrics) for the full metric list.
