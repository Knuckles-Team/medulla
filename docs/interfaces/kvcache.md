# KV-cache interface (vLLM / LMCache shared blocks)

Medulla can act as a **tiered, shared LLM KV-block cache** — an LMCache/vLLM-style remote backend
so parallel-deployed inference instances share KV blocks by token-hash (prefix-cache dedup) and survive
OOM by offloading blocks to RAM/disk. This is a distinct modality from the vector [ANN](vector.md) index:
ANN stores fixed-dimension embedding vectors; the KV-cache stores opaque attention KV **blocks** keyed by
a token-hash.

> Status snapshot: the tiered store (MEDULLA-185), the shared multi-instance backend (MEDULLA-186), and the HTTP
> server + vLLM/LMCache connector (MEDULLA-KG.backend.is-configured-so-co) are shipped. Pure-Rust, in the one main build. See the
> [capability matrix](../capabilities.md).

## Where the engine sits: the caching levels (L0 GPU → L1 CPU → L2 engine)

The engine is the **L2 tier** in the layered KV-cache hierarchy vLLM and LMCache build on top of it —
the widest, slowest, most persistent tier, and the only one that **dedups and survives everything**.
Each level up is smaller/faster/more volatile. (The vLLM- and LMCache-side wiring is documented in
meristem's `docs/guides/kvcache-vllm-lmcache.md` and `services/vllm/AGENTS.md`; this mirrors the
concept engine-side.)

```mermaid
flowchart TD
    req["inference request<br/>(shared prefix)"] --> L0
    subgraph vllm["vLLM (GPU host)"]
      L0["L0 · GPU HBM<br/>native prefix cache<br/>(--enable-prefix-caching)<br/>⟲ lost on vLLM restart"]
    end
    subgraph lm["LMCache (decoupled lmcache server)"]
      L1["L1 · CPU RAM<br/>--l1-size-gb<br/>✓ survives vLLM restart"]
    end
    subgraph eg["Medulla (kvcache-server, this engine)"]
      L2["L2 · durable + dedup<br/>MEDULLA-185 hot/warm/cold tiers<br/>MEDULLA-186 content-addressed dedup<br/>✓ survives server restart · persists · shared cross-instance"]
    end
    L0 -->|"miss / evict · offload KV (+ Mamba state) via CUDA-IPC"| L1
    L1 -->|"miss / evict · resp or MEDULLA-KG.backend.is-configured-so-co native adapter"| L2
    L2 -.->|"retrieve on cold GPU"| L1
    L1 -.->|"load back into HBM"| L0
```

- **L0** = vLLM's in-process GPU prefix cache — fastest, but lost on restart and per-worker.
- **L1** = LMCache's CPU-RAM tier — survives a vLLM restart (the cross-restart win); still per-box.
- **L2** = **this engine** (`kvcache-server`): the durable, content-addressed, deduplicating tier that
  survives everything and is **shared across instances** — two workers that PUT the same token-hash
  store the bytes **once**. LMCache reaches it either via the built-in `resp` Redis wire or the
  engine-native MEDULLA-KG.backend.is-configured-so-co HTTP adapter (dedup + live `/kv/stats`).

## The tiered store (MEDULLA-185, crate `medulla-kvcache`)

A tiered key→block cache with automatic promotion/demotion (paging) on access + capacity pressure:

| Tier | Backing | Policy |
|------|---------|--------|
| **hot** | in-RAM | LRU + importance/recency scoring |
| **warm** | compressed-RAM | demoted from hot under pressure |
| **cold** | redb / blob CAS | evicted-but-durable; re-promotes on access |

`get`/`put`/`pin`/`evict` operate across the tiers — the substrate that lets a KV cache survive OOM by
offloading to RAM/disk instead of dropping blocks.

## Shared multi-instance backend (MEDULLA-186)

A `SharedKvBackend` trait + a **content-addressed shared index** so parallel-deployed engine / vLLM
instances share KV blocks: blocks are hash-keyed, deduplicated, and ref-counted, and a lookup/publish API
lets an external vLLM/LMCache connector fetch or store a block by its token-hash. Two workers that PUT the
same token-hash store the bytes **once** — the LMCache dedup / prefix-cache win.

## Networked (durable, fleet-shared) backend — `SharedKvStoreBackend`

The `SharedKvIndex` above is **in-process + ephemeral**. `SharedKvStoreBackend`
(`crates/medulla-wire-msg/src/kvcache_http/shared_store.rs`) is the SAME `SharedKvBackend` seam over the engine's
**durable, mutation-store-backed KV store** (`kv.redb`, the store the `KvGet`/`KvPut` wire methods own).
Select it with `MEDULLA_KVCACHE_BACKEND=durable`. Then:

- **Fleet-shared through the engine** — every serving instance that reaches this engine (over `/kv` or the
  `KvGet`/`KvPut` wire) reads/writes ONE `kv.redb`, so a prefix block instance A PUTs is a HIT for instance B.
- **Survives a restart** — commit-before-ack redb durability; the shared L2 cache is durable.
- **Fleet-wide invalidation** — the derived-context data-version epoch is persisted, so a graph write on one
  node invalidates stale context for all of them (pure content-addressed pages are immune). Stale disk is
  reclaimed out of band via the bounded `retire_stale` sweep (reads gate lazily meanwhile).
- **Graph-topology-aware paging** — `page_in_ranked` pages the most graph-central nodes' KV blocks into RAM
  first, using the resident graph's own PageRank/centrality (`medulla_graph_algos::graph_importance`) as the locality
  signal, and seeds the LMCacheMPConnector snapshot→branch working layer.
- **Hit-rate metrics** — atomic `get_hits`/`get_misses`/`dedup_hits`/`put_new`/`stale_missed` feed `/kv/stats`
  and a periodic `tracing` hit-rate line (`target: medulla::kvcache`), in the W3.7 Seam-6 export shape.

## HTTP server + connector (MEDULLA-KG.backend.is-configured-so-co, feature `kvcache-server`)

A gated HTTP surface over the `SharedKvBackend`:

```bash
MEDULLA_KVCACHE_ADDR=127.0.0.1:9130 \
MEDULLA_KVCACHE_TOKEN=$SECRET \
  medulla-server --persist-dir "${GRAPH_SERVICE_PERSIST_DIR:?}"   # --features "kvcache-server server"
```

| Route | Behaviour |
|-------|-----------|
| `PUT /kv/<hash>` (binary body) | store the block under `<hash>` (`201 Created`; a duplicate stores once) |
| `GET /kv/<hash>` | the block bytes (`200`) or `404` if absent |
| `GET /kv/<hash>/exists` | `200` JSON `{"hash":…,"exists":bool}` (a cheap existence probe) |
| `GET /kv/stats` | `200` JSON occupancy + dedup stats |

```bash
auth_header="Authorization: Bearer ${MEDULLA_KVCACHE_TOKEN:?}"
curl -s -H "$auth_header" -XPUT --data-binary @block.bin http://127.0.0.1:9130/kv/<token-hash>
curl -s -H "$auth_header" http://127.0.0.1:9130/kv/<token-hash>
curl -s -H "$auth_header" http://127.0.0.1:9130/kv/<token-hash>/exists
curl -s -H "$auth_header" http://127.0.0.1:9130/kv/stats
```

- **Auth**: mandatory verified JWT or runtime-injected bearer
  `MEDULLA_KVCACHE_TOKEN` (`Authorization: Bearer …`). The listener fails
  closed when neither mode is configured.
- **Who shares it**: everybody with an accepted token reads and writes the same cache. It is for services,
  not for people: a token here gives no person a cache of their own.
- **TLS client trust**: plain HTTP is accepted only for explicit loopback URLs.
  Non-loopback endpoints require HTTPS. Configure trust through standard
  `SSL_CERT_FILE`, `REQUESTS_CA_BUNDLE`, or `SSL_CERT_DIR`; the optional
  `MEDULLA_KVCACHE_CLIENT_CERT` / `_CLIENT_KEY` pair supplies mTLS
  identity. Peer verification is mandatory and has no runtime bypass.

## Mixed-precision renditions and attention-guided promotion (MEDULLA-DURABLE-KERNEL-R083.9)

A long-context session keeps a low-bit copy of every block in accelerator memory and a `q8` copy in host memory.
The engine stores each block in up to three **renditions** (`raw`, `q8`, and the low-bit `k2v1-g128`) as opaque bytes
and owns the **promotion choice**: the connector reports how much attention each block drew, and the engine answers
with the blocks to promote to `q8` and the blocks to demote.

| Route | Behaviour |
|-------|-----------|
| `PUT /kv/<hash>` with `x-medulla-kv-precision: q8\|k2v1-g128\|raw` | store that rendition (`201` new, `200` dedup). A `k2v1-g128` put needs the `q8` rendition first (`409 KV_PRECISION_BASE_MISSING`) |
| `GET` / `HEAD /kv/<hash>` with the same header | serve or probe that rendition; a missing non-raw rendition is `404 KV_PRECISION_UNAVAILABLE` |
| `x-medulla-kv-session: <session>` on a `PUT` | charge the bytes to the session's host-memory budget (`507 KV_SESSION_BUDGET_EXCEEDED` past `kvcache.session_max_bytes`) |
| `POST /kv/attention/<session>` | one attention report in, `{"step","promote":[…],"demote":[…]}` out; the promoted `q8` renditions are warmed to the HOT rung |
| `DELETE /kv/attention/<session>` | end the session and clear its tally (`204`) |

The Python client carries the same calls: `RemoteKVConnector.put_rendition`, `get_rendition`, `report_attention` and
`end_session`; a transport failure or timeout is a miss and the caller keeps its current promoted set. The knobs are
`kvcache.promote_*`, `kvcache.attention_*` and `kvcache.session_max_bytes`; the wire contract is in the
`durable-graph-kernel` spec (`contracts/kv-renditions-and-promotion.md`).

### Deployment profile for long contexts

The defaults suit short prompts: `kvcache.hot_bytes` is 1 GiB, so a `q8` copy of a long context spills to the WARM and
COLD rungs and the promotion warm-up cannot hold it in memory. For contexts of hundreds of thousands of tokens, raise
the HOT budget to the size of the `q8` copy plus headroom, and size the host for it.

- **Sizing.** vLLM charges about 73 KB per token for Inkling 2 Mini (`thinkingmachines/inkling-2-mini`, vLLM
  0.35.0rc1) at its default 16-bit cache dtype, much of it short-convolution state rather than attention KV. The `q8`
  copy is therefore at most 73 KB times the context: **at most about 69 GiB of host memory at 1 000 000 tokens**. Read
  the stored bytes per token from `GET /kv/stats` after the first prompt and size `kvcache.hot_bytes` from that.
- **Settings** (each knob is a `--knob <name>=<value>` option or the environment variable shown):

  | Knob | Environment variable | Long-context value |
  |------|----------------------|--------------------|
  | `kvcache.hot_bytes` | `MEDULLA_KVCACHE_HOT_BYTES` | the `q8` copy plus headroom, for example `85899345920` (80 GiB) for 1M tokens |
  | `kvcache.warm_bytes` | `MEDULLA_KVCACHE_WARM_BYTES` | at least the default 4 GiB |
  | `kvcache.session_max_bytes` | `MEDULLA_KVCACHE_SESSION_MAX_BYTES` | at least the `q8` copy plus the low-bit copy; the default 96 GiB covers 1M tokens |

- **Host memory.** Plan the host for `hot_bytes + warm_bytes` plus the operating system and the engine's own working
  set; the cold rung is on disk (`kvcache.cold_bytes`, default 64 GiB, holds the low-bit renditions and demoted copies).
  A `hot_bytes` above the available memory makes the host swap, which is worse than a cold read.
- **Check.** After the first report, `GET /kv/stats` shows the rendition counts and bytes under `renditions` and the
  report totals under `promote`; `tiers.hot_bytes` should hold the promoted `q8` renditions and `tiers.demotions_to_cold`
  should stop growing during decoding.

## LMCache remote-backend contract

The server shapes the **LMCache remote-backend** contract, so an external vLLM/LMCache instance points its
remote KV backend at this endpoint to fetch/store blocks (OOM-offload + cross-instance reuse). For the wire
contract, block key derivation, and the connector adapter, see the architecture note:
[kvcache-remote-backend](../architecture/kvcache_remote_backend.md).

---

**See also:** [Capabilities matrix](../capabilities.md) · [KV-cache remote backend](../architecture/kvcache_remote_backend.md) · [Key-value & Blob](kv_blob.md) · [Client Drivers](clients.md) · [Connecting (per-wire guide)](connecting.md).
