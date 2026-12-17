//! medulla-pyengine — the in-process PyO3 embedding of the medulla engine core
//! (unified-binary program, workstream W-A; see
//! `docs/architecture/unified-inprocess-engine.md` for the full design, and
//! `plans/pyengine/MEDULLA-PYENGINE-PLAN.md` for the Wave 0/Wave 1 execution plan
//! this file's shape follows).
//!
//! ## What this is
//!
//! The out-of-process shape (the scale-out default) reaches `medulla-core`'s
//! `GraphCore`/`GraphRegistry` through the Tokio UDS/TCP server: every call pays
//! *serialize -> socket round-trip -> deserialize* against a SEPARATE process
//! (see the facade `AGENTS.md`, "why this drives architecture decisions"). This
//! crate is the OTHER shape: it embeds the SAME `medulla-core` types directly in the
//! Python process as a pyo3 extension module (`medulla.engine`), so a
//! call is a plain Rust function call — no socket, no MessagePack framing, no
//! separate process to round-trip against.
//!
//! ## Why a separate crate (not a module in the facade)
//!
//! The main `medulla` wheel is a maturin `bindings = "bin"` build (it
//! ships the `medulla-server` binary; see `scripts/check_no_pyo3.sh`,
//! which asserts there is no pyo3 anywhere in `src/`/`medulla/`/the
//! top-level `Cargo.toml`/`pyproject.toml` — the SCALE-OUT build's contract). A
//! crate cannot be both a `bindings = "bin"` target and a pyo3 `cdylib` in the
//! same maturin invocation, so — mirroring `crates/medulla-numeric`'s proven "one
//! kernel, two surfaces" split — this binding lives in its OWN crate with its
//! OWN `pyproject.toml`, built with a SEPARATE `maturin build -m
//! crates/medulla-pyengine/Cargo.toml --features python` invocation. The resulting
//! `medulla.engine` extension is meant to be injected into the main
//! server wheel exactly the way `scripts/inject_numeric_kernel.py` already
//! injects `medulla.numeric` (a `scripts/inject_pyengine.py` sibling is
//! follow-up packaging work — BUG-PE-002 in the plan's bug register: as of
//! Wave 0, nothing built here is reachable from a shipped wheel yet).
//!
//! It also cannot depend on the `medulla` facade crate itself: the
//! workspace DAG is `medulla-types -> medulla-ann -> medulla-core -> medulla-compute ->
//! medulla` (facade at the TOP), and the facade optionally depends on
//! THIS crate (feature `pyo3-engine`) so `cargo build --features pyo3-engine`
//! at the repo root actually compiles it — a dependency in the other direction
//! would cycle. So this crate talks to `medulla-core` (and, behind per-domain
//! features added in Wave 0 §4.5, the leaf compute/query crates that also sit
//! below the facade — `medulla-compute`, `medulla-query`, `medulla-plan`, `medulla-tsdb`, `medulla-rdf`,
//! `medulla-jobs`, `medulla-statechart`, `medulla-wasm`) directly: the same layer the facade's
//! own `src/embedded.rs` (`EmbeddedEngine`, the SQLite-style in-process Rust
//! API) talks to. This crate is that SAME "engine core, in-process, no
//! socket" idea, reachable from `crates/`, where the facade cannot be a
//! dependency. The two are NOT the same code — `EmbeddedEngine` additionally
//! wires the redb durable store + the `query`/`cypher` surfaces — but they are
//! the SAME pattern against the SAME `GraphCore`/`GraphRegistry`, no engine
//! logic duplicated.
//!
//! ## Wave 0 — the foundation every domain lane builds on
//!
//! This file pre-declares one module + one stub pyclass + one `PyEngine`
//! accessor per Wave-1 domain lane (`MEDULLA-PYENGINE-PLAN.md` §4.1) — sub-objects,
//! ONE `#[pyclass]` per domain per file, mirroring how `medulla/client.py`'s
//! `MedullaClient` exposes `.nodes`/`.edges`/`.finance`/... as
//! sub-clients. Sub-objects (not multiple `#[pymethods]` blocks split across
//! files for one `#[pyclass]`) because pyo3 0.29's support for the latter is
//! unverified; the sub-object design sidesteps the question entirely and this
//! session did not have to test the alternative, since every domain got its
//! own real `#[pyclass]`/`impl`/file from the start.
//!
//! Two shared contracts every domain module threads through, also built here:
//! - [`authority::EmbeddedAuthority`] — per-agent Row-Level Security (§4.3).
//! - [`errors::map_engine_error`] — the ONE error-mapping function onto
//!   `medulla.client`'s existing typed exceptions (§4.4), replacing
//!   the prototype's ad hoc `map_err(PyKeyError::new_err)` calls.
//!
//! ## Durability — an explicit, documented seam, not a silent no-op
//!
//! `MEDULLA-PYENGINE-PLAN.md` §4.2 asks Wave 0 to hoist `src/mutation_apply.rs`'s
//! transport-agnostic "resolve graph, apply Method, commit durably" glue down
//! into `medulla-core`, shared between `src/embedded.rs`'s `EmbeddedEngine` and this
//! crate, BEFORE any lane needs durability. That hoist is genuinely the
//! largest, highest-risk item the plan describes (moving/refactoring 788 lines
//! that today live at the facade layer) — too large to land safely inside this
//! Wave-0 session alongside the other four deliverables without an
//! unacceptable risk of leaving it half-migrated. Per the plan's own
//! documented fallback (§4.2, "flag this decision explicitly ... do not
//! silently choose it"): Wave 0 ships WITHOUT the hoist. `Engine.new()` still
//! gains the `persist_dir` parameter the plan requires, with NO silent
//! default in either direction (BUG-PE-003): `persist_dir=None` is refused
//! outright, `persist_dir=":memory:"` is the one explicit ephemeral opt-in
//! (matching `medulla/embedded.py`'s own shape — that module reads
//! `GRAPH_SERVICE_PERSIST_DIR` and raises if unset rather than falling back),
//! and any other path is ALSO refused (a loud `PyResult` error, never a
//! silently-discarded parameter — see BUG-PE-003 in the plan's bug register,
//! and `py::PyEngine::new`'s own doc comment below for the exact reasoning:
//! silently accepting a `persist_dir` this crate cannot yet honor is
//! precisely the class of bug that has already destroyed a production graph
//! once, via a DIFFERENT silent fallback in `agent-utilities`). The hoist
//! remains open follow-up work that every write-touching Wave-1 lane
//! (`graph_ops`, `txn`, `rdf`, `streaming`, `jobs`) blocks on before merging
//! its own final PR.
//!
//! **Single-writer-per-persist-dir, intra-process (answered this Wave, not
//! yet exercised — no lane has wired `persist_dir` to it):**
//! `src/persist_lock.rs`'s existing `PersistDirLock::acquire` (the pattern
//! the durability lane should reuse per §4.2, not reinvent) takes an
//! exclusive advisory `flock` via the `fs4` crate. Verified empirically this
//! session (a throwaway two-open-same-process probe, `fs4::try_lock_exclusive`):
//! BSD-style `flock` is scoped to the OPEN FILE DESCRIPTION, not the
//! process — a SECOND independent `File::open` + `try_lock_exclusive` on the
//! SAME path, even from the SAME process, returns `Ok(false)` (lock denied),
//! identically to a second OS process. **Consequence: if the durability lane
//! reuses `persist_lock.rs` as-is, two `Engine()` instances in one process
//! CANNOT share one `persist_dir`** — the second construction fails the lock
//! and refuses to start, exactly like two separate processes today. A lane
//! that wants intra-process multi-instance sharing of one `persist_dir` needs
//! a DELIBERATE addition (e.g. a process-local `Arc`-refcounted lock cache
//! keyed by canonical path, so a second in-process `Engine()` on the same
//! dir reuses the first's held lock instead of opening its own file
//! description) — not something this existing lock pattern gives for free.
//!
//! ## Batching discipline (non-negotiable, `AGENTS.md`)
//!
//! Every exposed method here is a batch primitive over graph-resident data —
//! ONE `#[pymethods]` call does ONE engine mutation/read, matching the wire
//! protocol's own `Method::AddNode` / `Method::GetNodeProperties` shape 1:1. A
//! caller driving N independent nodes calls this N times because it has N
//! independent ops to do — but bulk work must get a real batch method here
//! (mirroring the wire's `Method::BatchUpdate` / `GetNodePropertiesBatch`)
//! rather than a per-element Python loop; see the design doc.
//!
//! ## GIL
//!
//! Every `python`-feature method releases the GIL for the actual engine call
//! via `Python::detach` (pyo3 0.29's name for what earlier pyo3 releases called
//! `Python::allow_threads` — same contract: run a closure with the GIL
//! released) — the Rust-side mutation never holds the Python interpreter lock.
//! Error mapping ([`errors::map_engine_error`]) re-attaches the GIL only on
//! the error path (a cached, GIL-synchronized module lookup, not a per-call
//! cost on the success path — see `errors.rs`'s own doc for why this matters:
//! the entire premise of this crate is beating the socket transport's
//! round-trip floor, so nothing here reintroduces per-call overhead on the
//! path that actually has to be fast).
//!
//! ## What this prototype's original 5 methods still do NOT do
//!
//! Real batch ops beyond one node/edge per call, and `eg2.`-style identity
//! (deliberately out of scope in-process — design doc §7). What Wave 0 adds on
//! top: per-agent RLS threading (proven end-to-end for the two read methods,
//! `get_node_properties`/`has_node`) and typed error mapping (proven for all
//! five). Durable persistence remains the explicit seam described above.

use std::sync::Arc;

use medulla_core::registry::GraphRegistry;
use medulla_graph_core::graph::GraphCore;
use medulla_protocol_types_result_contract::support_04::GraphType;
use parking_lot::RwLock;
use serde_json::{json, Value};

/// A shared, cheaply-cloneable handle to one in-process engine's graph
/// registry. Plain `medulla-core` types only — no pyo3 dependency — so this half is
/// unit-testable with a bare `cargo test -p medulla-pyengine` (no `python` feature
/// needed), exactly like `crates/medulla-numeric`'s pure `linalg`/`reductions`
/// modules are testable without its `python` feature.
pub type SharedRegistry = Arc<RwLock<GraphRegistry>>;

/// Open a fresh in-memory registry (`__commons__` pre-created, matching
/// `GraphRegistry::new()`'s own invariant).
pub fn new_registry() -> SharedRegistry {
    Arc::new(RwLock::new(GraphRegistry::new()))
}

/// Create a named graph. Errs if the name already exists (matching
/// `GraphRegistry::create_graph`'s own contract) — `__commons__` always exists
/// already, so creating it again is one such error.
///
/// A fresh graph is never pristine: the served lifecycle seeds engine-created
/// nodes into every new graph — the catalog emitter's graph-registration asset
/// (MEDULLA-TYPED-PACKS-R108.3), the four catalog stored queries (R108.17) and
/// the named-graph marker (the RDF path's `register_named_graph`). The
/// prototype's bare registry has none of the RDF/catalog machinery that
/// produces them, so [`seed_engine_created_nodes`] replicates the same node
/// set — the same ids, the same node shapes — directly on the graph's core, so
/// node-shaped reads (`NodeCount`, `HasNode`, …) agree across the two
/// transports.
pub fn create_graph(registry: &SharedRegistry, name: &str) -> Result<(), String> {
    let core = {
        let mut registry = registry.write();
        registry.create_graph(name, GraphType::Global, None)?;
        Arc::clone(
            &registry
                .get(name)
                .ok_or_else(|| format!("INVALID_ARGUMENT: graph '{name}' not found"))?
                .core,
        )
    };
    seed_engine_created_nodes(&core, name);
    Ok(())
}

/// The engine-created nodes a fresh graph carries: the exact set the served
/// CreateGraph lifecycle seeds (3 catalog asset nodes + 8 catalog stored-query
/// nodes + 1 named-graph marker = 12 nodes).
///
/// Every id and node shape mirrors its served counterpart:
/// * the asset subject/class nodes are the RDF-lowered form of the emitter's
///   graph-registration triples (`medulla-catalog`'s `src/emit.rs`
///   `asset_node`/`encode` plus `medulla-rdf`'s `src/mapping.rs`
///   `subject_id`/`term_node_id` — a lowered IRI is a `<IRI>` node id);
/// * the `cat:Asset` node is the parent typing the served write path
///   materializes (MEDULLA-TYPED-PACKS-R108.6, `materialize_parent_asset_types`
///   in `medulla-h-sparql`'s `src/rdf/catalog_guard.rs`): an asset subject
///   typed `cat:KnowledgeGraph` is also typed `cat:Asset`, and the graph core
///   indexes that object IRI as a node, so the served count carries it;
/// * the query/head nodes and their properties are what `medulla-h-query`'s
///   `seed_catalog_queries`/`catalog_query_seed_nodes` write for the four
///   registered queries (R108.17);
/// * the marker is `medulla-rdf`'s `register_named_graph` node.
///
/// The served nodes additionally carry the commit's own evidence (owner and
/// steward links, the graph revision, the changed-at time) and the creator's
/// principal as author/author_tenant; the prototype's bare creation has none
/// of that evidence and no creator, so those fields stay empty or absent here.
fn seed_engine_created_nodes(core: &GraphCore, graph_name: &str) {
    // 1. The catalog emitter's graph-registration asset (R108.3): the subject
    //    node and its `rdf:type` class node the emit's RDF lowering leaves in
    //    the new graph.
    let class_iri = "https://knuckles-team.github.io/ontology/catalog#KnowledgeGraph";
    let subject = format!("<urn:medulla:asset:graph:{}>", encode_asset_id(graph_name));
    seed_node(
        core,
        subject,
        json!({
            "type": class_iri,
            "https://knuckles-team.github.io/ontology/catalog#sourceRecord": format!("graph:{graph_name}"),
            "https://knuckles-team.github.io/ontology/catalog#flag": "owner_missing",
        }),
    );
    seed_node(core, format!("<{class_iri}>"), json!({}));
    // MEDULLA-TYPED-PACKS-R108.6: the served write path also types the asset
    // subject `cat:Asset` (its class sits at or below `cat:Asset`), and the
    // graph core indexes that object IRI as a node — the seed replicates it.
    seed_node(
        core,
        "<https://knuckles-team.github.io/ontology/catalog#Asset>".to_string(),
        json!({}),
    );

    // 2. The catalog stored queries (R108.17): each registered query's version
    //    node and head node, in the shape `StoredQueryPut` publishes.
    for query in medulla_source_types::catalog_queries::catalog_queries() {
        let stored = json!({
            "type": "StoredQuery",
            "name": query.name,
            "version": query.version,
            "author": "",
            "author_tenant": "",
            "query": serde_json::to_value(&query).unwrap_or_default(),
        });
        seed_node(
            core,
            format!("stored_query:{}:{}", query.name, query.version),
            engine_row_tags(stored),
        );
        let head = json!({
            "type": "StoredQueryHead",
            "name": query.name,
            "author": "",
            "latest": query.version,
        });
        seed_node(
            core,
            format!("stored_query_head:{}", query.name),
            engine_row_tags(head),
        );
    }

    // 3. The named-graph marker linking the graph to its RDF dataset.
    seed_node(
        core,
        format!("__named_graph__:{graph_name}"),
        json!({"type": "NamedGraph", "graph_name": graph_name}),
    );
}

/// The row tags the served stored-query seed stamps on every node it writes
/// (`tagged` in `medulla-h-query`'s `stored_query.rs`): the author as owner,
/// the org scope and the tenant stamp — engine-written nodes, so the row rules
/// would otherwise hide every one from each reader but `System`. The served
/// seed stamps the creator's principal and tenant; the prototype's creation
/// has no caller, so both stay empty.
fn engine_row_tags(mut props: Value) -> Value {
    if let Some(object) = props.as_object_mut() {
        object.insert("_owner_id".into(), json!(""));
        object.insert("_shared_scope".into(), json!("org"));
        object.insert(
            medulla_types::tenant_identity::NODE_TENANT_PROPERTY.into(),
            json!(""),
        );
    }
    props
}

/// Writes one seeded node. The blob is the same MessagePack encoding every
/// served writer produces (`rmp_serde::to_vec_named`, the encoding
/// `medulla-h-query`'s `msgpack_bytes` and `register_named_graph`'s own
/// `.unwrap_or_default()` use); the small static values below cannot fail to
/// encode, and the fallback matches that precedent.
fn seed_node(core: &GraphCore, node_id: String, props: Value) {
    let blob = rmp_serde::to_vec_named(&props).unwrap_or_default();
    core.add_node(node_id, blob);
}

/// Percent-encodes an asset id the way the catalog emitter does
/// (`medulla-catalog`'s `src/emit.rs` `encode`): every byte outside
/// `[A-Za-z0-9-._~]` becomes `%XX`.
fn encode_asset_id(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Resolve `graph`'s core, or a descriptive error for an unrecognized graph
/// name (matching the wire dispatch's own "graph not found" behavior).
pub fn resolve_core(registry: &SharedRegistry, graph: &str) -> Result<Arc<GraphCore>, String> {
    registry
        .read()
        .get(graph)
        .map(|entry| Arc::clone(&entry.core))
        .ok_or_else(|| format!("INVALID_ARGUMENT: graph '{graph}' not found"))
}

// ---------------------------------------------------------------------------
// The shared RLS contract (§4.3). Pure `medulla-core` types only — no pyo3 — so it
// compiles (and is unit-tested) in the pure half too, same reasoning as
// `SharedRegistry` above.
// ---------------------------------------------------------------------------
mod authority;

// Machine identity, lifecycle and hosts-file functions (MEDULLA-MACHINE-R007). Pure Rust with no
// pyo3, so it is unit-tested without an interpreter; the `python` module below exposes it.
#[cfg(any(feature = "python", test))]
mod machine;

// ---------------------------------------------------------------------------
// Python surface — pyo3 extension module `medulla.engine`.
// Gated behind the `python` feature so a plain rlib consumer of this crate
// (and a bare `cargo build -p medulla-pyengine`) pulls no pyo3 at all — mirrors
// crates/medulla-numeric's `py` module split exactly.
// ---------------------------------------------------------------------------

// The shared error-mapping contract (§4.4) — pyo3 types only, so gated with
// every domain module below.
#[cfg(feature = "python")]
mod errors;

// One module per Wave-1 domain lane (§4.1), declared ONCE, here, so no future
// lane ever adds a `mod` line to this file. Each points at an already-created
// near-empty stub file (`crates/medulla-pyengine/src/<domain>.rs`) — see those
// files' own doc comments.
#[cfg(feature = "python")]
mod admin_ctl;
#[cfg(feature = "python")]
mod blob;
#[cfg(feature = "python")]
mod broker;
#[cfg(feature = "python")]
mod channels;
#[cfg(feature = "python")]
mod cluster_ctl;
#[cfg(feature = "python")]
mod datascience;
#[cfg(feature = "python")]
mod finance;
#[cfg(feature = "python")]
mod graph_ops;
#[cfg(feature = "python")]
mod graphlearn;
#[cfg(feature = "python")]
mod identity;
#[cfg(feature = "python")]
mod jobs;
#[cfg(feature = "python")]
mod kv;
#[cfg(feature = "python")]
mod longtail;
#[cfg(feature = "python")]
mod mining;
#[cfg(feature = "python")]
mod modality;
#[cfg(feature = "python")]
mod pipeline;
#[cfg(feature = "python")]
mod query;
#[cfg(feature = "python")]
mod rbac;
#[cfg(feature = "python")]
mod rdf;
#[cfg(feature = "python")]
mod sqlite_file;
#[cfg(feature = "python")]
mod statechart;
#[cfg(feature = "python")]
mod streaming;
#[cfg(feature = "python")]
mod timeseries;
#[cfg(feature = "python")]
mod txn;
#[cfg(feature = "python")]
mod wasm_udf;

#[cfg(feature = "python")]
// pyo3 macro-generated code triggers a couple of unavoidable lints (the same
// ones crates/medulla-numeric's own `py` module allows, for the same reason): a
// PyErr `.into()` round-trip, and cfgs the pyo3 macros emit that this Rust
// toolchain doesn't otherwise declare. Scoped to this optional extension
// module only.
#[allow(clippy::useless_conversion, unexpected_cfgs)]
mod py {
    use super::authority::EmbeddedAuthority;
    use super::errors::map_engine_error;
    use super::{create_graph, new_registry, resolve_core, SharedRegistry};
    use medulla_protocol_types::protocol::Method;
    use medulla_server_api_knob_config::mutation_batch::node_stamp::{
        stamp_one, NodeWriter, OwnerStamp,
    };
    use medulla_types::tenant_identity::tenant_scope_of;
    use pyo3::prelude::*;
    use pyo3::types::PyBytes;

    /// Sentinel `persist_dir` value meaning "explicit, deliberate ephemeral
    /// in-memory — never a real path." Matches `medulla/embedded.py`'s
    /// own shape (Python lane, commit `c18180f2`): that module reads
    /// `GRAPH_SERVICE_PERSIST_DIR` and RAISES if it is unset rather than
    /// silently falling back, with `persist_dir=":memory:"` as the one
    /// explicit opt-out a caller can pass instead. Threading the SAME
    /// sentinel through `PyEngine::new` (rather than treating a bare
    /// `persist_dir=None` as "ephemeral") means neither side of the
    /// transport has a silent default — see BUG-PE-003.
    const MEMORY_SENTINEL: &str = ":memory:";

    /// One in-process handle to the engine core — the pyo3-visible analogue of
    /// `medulla::embedded::EmbeddedEngine`, minus durability (see this
    /// crate's top-level doc, "Durability" section).
    ///
    /// Cheaply cloneable internally (`Arc`-backed registry, `Arc`-backed
    /// authority): several Python call sites sharing one `Engine()` instance
    /// drive ONE in-process engine with ONE asserted caller identity.
    #[pyclass(module = "medulla.engine", name = "Engine")]
    struct PyEngine {
        registry: SharedRegistry,
        authority: EmbeddedAuthority,
    }

    #[pymethods]
    impl PyEngine {
        /// First-run, explicit System identity provisioning for an embedded
        /// deployment. The in-process owner must call this before serving
        /// asserted identities; construction never grants System implicitly.
        fn bootstrap_system_identity(&mut self, agent_id: String) -> PyResult<()> {
            self.authority
                .bootstrap_system_identity(agent_id)
                .map_err(map_engine_error)
        }

        /// Open a fresh in-memory engine, optionally binding a caller identity
        /// (`agent_id`/`tenant` — design doc §7: a deployment-identity
        /// assertion, bound once, at construction time, not re-verified per
        /// call) and a `persist_dir`.
        ///
        /// `persist_dir` has NO silent default (BUG-PE-003): `None` is
        /// REFUSED outright (a caller must decide), `Some(":memory:")` is the
        /// one explicit ephemeral opt-in (logged once, loudly, below), and
        /// any OTHER `Some(path)` is ALSO refused for now — this crate has no
        /// durable storage wiring yet (Wave 0 defers the `medulla-core`
        /// durability hoist, `MEDULLA-PYENGINE-PLAN.md` §4.2 — see this file's
        /// top-level "Durability" doc). Accepting a real path and quietly
        /// running in-memory-only would repeat, at this new call site, the
        /// EXACT bug class already recorded against the wire path
        /// (the meristem harness).
        #[new]
        #[pyo3(signature = (persist_dir=None, agent_id=None, tenant=None))]
        pub fn new(
            persist_dir: Option<String>,
            agent_id: Option<String>,
            tenant: Option<String>,
        ) -> PyResult<Self> {
            match persist_dir.as_deref() {
                None => {
                    return Err(map_engine_error(
                        "INVALID_ARGUMENT: persist_dir is required (no silent default, \
                         BUG-PE-003) \u{2014} pass persist_dir=\":memory:\" to explicitly opt \
                         into ephemeral in-memory storage, or a real directory once the \
                         durability lane (MEDULLA-PYENGINE-PLAN.md \u{a7}4.2) wires it."
                            .to_string(),
                    ));
                }
                Some(MEMORY_SENTINEL) => {
                    eprintln!(
                        "medulla-pyengine: Engine(persist_dir=\":memory:\") \u{2014} explicit \
                         ephemeral choice, running IN-MEMORY ONLY. Nothing durable; all graph \
                         state is lost on process exit."
                    );
                }
                Some(dir) => {
                    return Err(map_engine_error(format!(
                        "INVALID_ARGUMENT: persist_dir={dir:?} was given but medulla-pyengine has no \
                         durable storage wiring yet (Wave 0 defers this to the durability hoist, \
                         MEDULLA-PYENGINE-PLAN.md \u{a7}4.2). Refusing to start rather than silently \
                         discarding the path and running in-memory-only (BUG-PE-003) \u{2014} \
                         pass persist_dir=\":memory:\" until the durability lane lands, or this \
                         Engine is not what you want."
                    )));
                }
            }
            Ok(PyEngine {
                registry: new_registry(),
                authority: EmbeddedAuthority::new(agent_id, tenant),
            })
        }

        /// Create a named graph — ONE call, matching the wire `Method`
        /// (`CreateGraph`-shaped) this mirrors. Not RLS-scoped: creating a
        /// graph is not a row read, so [`EmbeddedAuthority`] is not consulted
        /// here (matches the wire dispatch: graph *creation* is a
        /// capability/admin-scoped operation, not a row-visibility one).
        fn create_graph(&self, py: Python<'_>, name: String) -> PyResult<()> {
            let registry = self.registry.clone();
            py.detach(move || create_graph(&registry, &name).map_err(map_engine_error))
        }

        /// AddNode — ONE batched call, no return payload (mirrors the wire
        /// `Method::AddNode`). `properties_msgpack` is the SAME MessagePack
        /// encoding `NodeClient.add` already produces client-side
        /// (`msgpack.packb`) for the socket transport. When this engine carries
        /// a caller and tenant, the shared writer stamp (MEDULLA-IDENTITY-R760.6)
        /// fills the node's missing tenant and owner before the blob is stored;
        /// a supplied stamp is preserved, never replaced.
        #[pyo3(signature = (graph, node_id, properties_msgpack, agent_id=None))]
        fn add_node(
            &self,
            py: Python<'_>,
            graph: String,
            node_id: String,
            properties_msgpack: Vec<u8>,
            agent_id: Option<String>,
        ) -> PyResult<()> {
            let registry = self.registry.clone();
            let authority = self.authority.clone();
            py.detach(move || {
                let core = resolve_core(&registry, &graph).map_err(map_engine_error)?;
                let mut method = Method::AddNode {
                    node_id,
                    properties_msgpack,
                };
                if let (Some(caller), Some(tenant)) = (
                    agent_id.as_deref().or(authority.agent_id()),
                    authority.tenant(),
                ) {
                    method = stamp_one(
                        method,
                        &NodeWriter {
                            principal: Some(caller),
                            tenant: &tenant_scope_of(tenant),
                            owner: if authority.isolation().is_system(caller) {
                                OwnerStamp::Never
                            } else {
                                OwnerStamp::Always
                            },
                        },
                    );
                }
                let Method::AddNode {
                    node_id,
                    properties_msgpack,
                    ..
                } = method
                else {
                    return Err(map_engine_error(
                        "INVALID_ARGUMENT: AddNode stamp changed method",
                    ));
                };
                core.add_node(node_id, properties_msgpack);
                Ok(())
            })
        }

        /// GetNodeProperties — the raw MessagePack blob, or `None` if the node
        /// is absent OR the resolved identity may not see it
        /// ([`EmbeddedAuthority::can_see_properties`] — the SAME
        /// `IsolationLayer::can_see_row` decision the wire dispatch's
        /// `GraphReadAuthority::filter_view` reaches for this row, closing
        /// the existence side channel exactly as the wire path does: an
        /// invisible row reads identically to an absent one, never a
        /// distinguishable "found but denied"). Python-side unpacks it with
        /// `msgpack.unpackb` exactly as it does today over the socket
        /// transport.
        ///
        /// `agent_id`, when given, OVERRIDES the identity this `Engine` was
        /// constructed with for this ONE call — the mechanism two principals
        /// sharing one embedded engine need for a genuine RLS differential
        /// test (`MEDULLA-PYENGINE-PLAN.md` §3's correctness bar, point 2; see
        /// `authority::EmbeddedAuthority::can_see_properties`'s own doc for
        /// why construction-time-only identity can't represent that case).
        /// `None` (the default) falls back to the construction-time identity,
        /// unchanged from before this parameter existed.
        #[pyo3(signature = (graph, node_id, agent_id=None))]
        fn get_node_properties(
            &self,
            py: Python<'_>,
            graph: String,
            node_id: String,
            agent_id: Option<String>,
        ) -> PyResult<Option<Py<PyBytes>>> {
            let registry = self.registry.clone();
            let authority = self.authority.clone();
            let raw = py.detach(move || -> PyResult<Option<Vec<u8>>> {
                let core = {
                    let guard = registry.read();
                    let entry = guard.get(&graph).ok_or_else(|| {
                        map_engine_error(format!("INVALID_ARGUMENT: graph '{graph}' not found"))
                    })?;
                    authority
                        .require_graph_read(
                            agent_id.as_deref(),
                            &graph,
                            entry.graph_type,
                            entry.owner.as_deref(),
                        )
                        .map_err(map_engine_error)?;
                    entry.core.clone()
                };
                let props = core.get_node_properties(&node_id);
                if !authority.can_see_properties(agent_id.as_deref(), props.as_deref()) {
                    return Ok(None);
                }
                Ok(props)
            })?;
            Ok(raw.map(|bytes| PyBytes::new(py, &bytes).unbind()))
        }

        /// `True` if `node_id` exists in `graph` AND the resolved identity may
        /// see it — an unrecognized graph name, an absent node, and a
        /// present-but-invisible node all read as `False`, the same
        /// existence-side-channel closure `get_node_properties` applies
        /// above. `agent_id` is the SAME per-call override as
        /// `get_node_properties` (see its doc comment).
        #[pyo3(signature = (graph, node_id, agent_id=None))]
        fn has_node(
            &self,
            py: Python<'_>,
            graph: String,
            node_id: String,
            agent_id: Option<String>,
        ) -> PyResult<bool> {
            let registry = self.registry.clone();
            let authority = self.authority.clone();
            py.detach(move || -> PyResult<bool> {
                let core = {
                    let guard = registry.read();
                    let Some(entry) = guard.get(&graph) else {
                        return Ok(false);
                    };
                    authority
                        .require_graph_read(
                            agent_id.as_deref(),
                            &graph,
                            entry.graph_type,
                            entry.owner.as_deref(),
                        )
                        .map_err(map_engine_error)?;
                    entry.core.clone()
                };
                if !core.has_node(&node_id) {
                    return Ok(false);
                }
                Ok(authority.can_see_properties(
                    agent_id.as_deref(),
                    core.get_node_properties(&node_id).as_deref(),
                ))
            })
        }

        /// Node count of `graph` (`0` for a graph that doesn't exist yet).
        /// NOT RLS-filtered — an accurate per-agent-visible count would need
        /// to evaluate every node's visibility (the `filter_view` shape, not
        /// the point-check `can_see_properties` these other methods use);
        /// left as the prototype's original unfiltered behavior. Flagged
        /// explicitly (`MEDULLA-PYENGINE-PLAN.md` bug register) rather than
        /// silently declared "done": the `graph_ops` Wave-1 lane should
        /// revisit this once it has a real `GraphView`-based read path.
        fn node_count(&self, py: Python<'_>, graph: String) -> usize {
            let registry = self.registry.clone();
            py.detach(move || {
                registry
                    .read()
                    .get(&graph)
                    .map(|entry| entry.core.node_count())
                    .unwrap_or(0)
            })
        }

        // ------------------------------------------------------------------
        // One thin accessor per Wave-1 domain lane (§4.1), written ONCE,
        // completely, here — every accessor is a cheap `Arc`-clone of the
        // SAME registry + authority this `Engine` already holds, never a
        // deep copy. A lane's own `#[pymethods]` block (in its own file)
        // grows; this list does not change for it to do so.
        // ------------------------------------------------------------------

        /// Thin accessor onto the `graph_ops` domain surface (Wave 1 lane
        /// fleshes out `crates/medulla-pyengine/src/graph_ops.rs`'s `#[pymethods]`
        /// block; this accessor's shape never needs to change for that).
        fn graph_ops(&self) -> super::graph_ops::PyGraphOpsOps {
            super::graph_ops::PyGraphOpsOps {
                registry: self.registry.clone(),
                authority: self.authority.clone(),
            }
        }

        /// Thin accessor onto the `query` domain surface (Wave 1 lane
        /// fleshes out `crates/medulla-pyengine/src/query.rs`'s `#[pymethods]`
        /// block; this accessor's shape never needs to change for that).
        fn query(&self) -> super::query::PyQueryOps {
            super::query::PyQueryOps {
                registry: self.registry.clone(),
                authority: self.authority.clone(),
            }
        }

        /// Thin accessor onto the `txn` domain surface (Wave 1 lane
        /// fleshes out `crates/medulla-pyengine/src/txn.rs`'s `#[pymethods]`
        /// block; this accessor's shape never needs to change for that).
        fn txn(&self) -> super::txn::PyTxnOps {
            super::txn::PyTxnOps {
                registry: self.registry.clone(),
                authority: self.authority.clone(),
            }
        }

        /// Thin accessor onto the `finance` domain surface (Wave 1 lane
        /// fleshes out `crates/medulla-pyengine/src/finance.rs`'s `#[pymethods]`
        /// block; this accessor's shape never needs to change for that).
        fn finance(&self) -> super::finance::PyFinanceOps {
            super::finance::PyFinanceOps {
                registry: self.registry.clone(),
                authority: self.authority.clone(),
            }
        }

        /// Thin accessor onto the `datascience` domain surface (Wave 1 lane
        /// fleshes out `crates/medulla-pyengine/src/datascience.rs`'s
        /// `#[pymethods]` block; this accessor's shape never needs to change
        /// for that).
        fn datascience(&self) -> super::datascience::PyDatascienceOps {
            super::datascience::PyDatascienceOps {
                registry: self.registry.clone(),
                authority: self.authority.clone(),
            }
        }

        /// Thin accessor onto the `mining` domain surface (Wave 1 lane
        /// fleshes out `crates/medulla-pyengine/src/mining.rs`'s `#[pymethods]`
        /// block; this accessor's shape never needs to change for that).
        fn mining(&self) -> super::mining::PyMiningOps {
            super::mining::PyMiningOps {
                registry: self.registry.clone(),
                authority: self.authority.clone(),
            }
        }

        /// Thin accessor onto the `graphlearn` domain surface (Wave 1 lane
        /// fleshes out `crates/medulla-pyengine/src/graphlearn.rs`'s
        /// `#[pymethods]` block; this accessor's shape never needs to change
        /// for that).
        fn graphlearn(&self) -> super::graphlearn::PyGraphlearnOps {
            super::graphlearn::PyGraphlearnOps {
                registry: self.registry.clone(),
                authority: self.authority.clone(),
            }
        }

        /// Thin accessor onto the `pipeline` domain surface (Wave 1 lane
        /// fleshes out `crates/medulla-pyengine/src/pipeline.rs`'s `#[pymethods]`
        /// block; this accessor's shape never needs to change for that).
        fn pipeline(&self) -> super::pipeline::PyPipelineOps {
            super::pipeline::PyPipelineOps {
                registry: self.registry.clone(),
                authority: self.authority.clone(),
            }
        }

        /// Thin accessor onto the `timeseries` domain surface (Wave 1 lane
        /// fleshes out `crates/medulla-pyengine/src/timeseries.rs`'s
        /// `#[pymethods]` block; this accessor's shape never needs to change
        /// for that).
        fn timeseries(&self) -> super::timeseries::PyTimeseriesOps {
            super::timeseries::PyTimeseriesOps {
                registry: self.registry.clone(),
                authority: self.authority.clone(),
            }
        }

        /// Thin accessor onto the `blob` domain surface (Wave 1 lane
        /// fleshes out `crates/medulla-pyengine/src/blob.rs`'s `#[pymethods]`
        /// block; this accessor's shape never needs to change for that).
        fn blob(&self) -> super::blob::PyBlobOps {
            super::blob::PyBlobOps {
                registry: self.registry.clone(),
                authority: self.authority.clone(),
            }
        }

        /// Thin accessor onto the `kv` domain surface (Wave 1 lane
        /// fleshes out `crates/medulla-pyengine/src/kv.rs`'s `#[pymethods]`
        /// block; this accessor's shape never needs to change for that).
        fn kv(&self) -> super::kv::PyKvOps {
            super::kv::PyKvOps {
                registry: self.registry.clone(),
                authority: self.authority.clone(),
            }
        }

        /// Thin accessor onto the `rdf` domain surface (Wave 1 lane
        /// fleshes out `crates/medulla-pyengine/src/rdf.rs`'s `#[pymethods]`
        /// block; this accessor's shape never needs to change for that).
        fn rdf(&self) -> super::rdf::PyRdfOps {
            super::rdf::PyRdfOps {
                registry: self.registry.clone(),
                authority: self.authority.clone(),
            }
        }

        /// Thin accessor onto the `streaming` domain surface (Wave 1 lane
        /// fleshes out `crates/medulla-pyengine/src/streaming.rs`'s
        /// `#[pymethods]` block; this accessor's shape never needs to change
        /// for that).
        fn streaming(&self) -> super::streaming::PyStreamingOps {
            super::streaming::PyStreamingOps {
                registry: self.registry.clone(),
                authority: self.authority.clone(),
            }
        }

        /// Thin accessor onto the `broker` domain surface (Wave 1 lane
        /// fleshes out `crates/medulla-pyengine/src/broker.rs`'s `#[pymethods]`
        /// block; this accessor's shape never needs to change for that).
        fn broker(&self) -> super::broker::PyBrokerOps {
            super::broker::PyBrokerOps {
                registry: self.registry.clone(),
                authority: self.authority.clone(),
            }
        }

        /// Thin accessor onto the `channels` domain surface (Wave 1 lane
        /// fleshes out `crates/medulla-pyengine/src/channels.rs`'s `#[pymethods]`
        /// block; this accessor's shape never needs to change for that).
        fn channels(&self) -> super::channels::PyChannelsOps {
            super::channels::PyChannelsOps {
                registry: self.registry.clone(),
                authority: self.authority.clone(),
            }
        }

        /// Thin accessor onto the `jobs` domain surface (Wave 1 lane
        /// fleshes out `crates/medulla-pyengine/src/jobs.rs`'s `#[pymethods]`
        /// block; this accessor's shape never needs to change for that).
        fn jobs(&self) -> super::jobs::PyJobsOps {
            super::jobs::PyJobsOps {
                registry: self.registry.clone(),
                authority: self.authority.clone(),
            }
        }

        /// Thin accessor onto the `statechart` domain surface (Wave 1 lane
        /// fleshes out `crates/medulla-pyengine/src/statechart.rs`'s
        /// `#[pymethods]` block; this accessor's shape never needs to change
        /// for that).
        fn statechart(&self) -> super::statechart::PyStatechartOps {
            super::statechart::PyStatechartOps {
                registry: self.registry.clone(),
                authority: self.authority.clone(),
            }
        }

        /// Thin accessor onto the `wasm_udf` domain surface (Wave 1 lane
        /// fleshes out `crates/medulla-pyengine/src/wasm_udf.rs`'s `#[pymethods]`
        /// block; this accessor's shape never needs to change for that).
        fn wasm_udf(&self) -> super::wasm_udf::PyWasmUdfOps {
            super::wasm_udf::PyWasmUdfOps {
                registry: self.registry.clone(),
                authority: self.authority.clone(),
            }
        }

        /// Thin accessor onto the `sqlite_file` domain surface (Wave 1 lane
        /// fleshes out `crates/medulla-pyengine/src/sqlite_file.rs`'s
        /// `#[pymethods]` block; this accessor's shape never needs to change
        /// for that).
        fn sqlite_file(&self) -> super::sqlite_file::PySqliteFileOps {
            super::sqlite_file::PySqliteFileOps {
                registry: self.registry.clone(),
                authority: self.authority.clone(),
            }
        }

        /// Thin accessor onto the `identity` domain surface (Wave 1 lane
        /// fleshes out `crates/medulla-pyengine/src/identity.rs`'s `#[pymethods]`
        /// block; this accessor's shape never needs to change for that).
        fn identity(&self) -> super::identity::PyIdentityOps {
            super::identity::PyIdentityOps {
                registry: self.registry.clone(),
                authority: self.authority.clone(),
            }
        }

        /// Thin accessor onto the `rbac` domain surface (Wave 1 lane
        /// fleshes out `crates/medulla-pyengine/src/rbac.rs`'s `#[pymethods]`
        /// block; this accessor's shape never needs to change for that).
        fn rbac(&self) -> super::rbac::PyRbacOps {
            super::rbac::PyRbacOps {
                registry: self.registry.clone(),
                authority: self.authority.clone(),
            }
        }

        /// Thin accessor onto the `admin_ctl` domain surface (Wave 1 lane
        /// fleshes out `crates/medulla-pyengine/src/admin_ctl.rs`'s
        /// `#[pymethods]` block; this accessor's shape never needs to change
        /// for that).
        fn admin_ctl(&self) -> super::admin_ctl::PyAdminCtlOps {
            super::admin_ctl::PyAdminCtlOps {
                registry: self.registry.clone(),
                authority: self.authority.clone(),
            }
        }

        /// Thin accessor onto the `cluster_ctl` domain surface (Wave 1 lane
        /// fleshes out `crates/medulla-pyengine/src/cluster_ctl.rs`'s
        /// `#[pymethods]` block; this accessor's shape never needs to change
        /// for that — see `MEDULLA-PYENGINE-PLAN.md` §2.4: this domain's real
        /// methods answer "not applicable in embedded mode," not cluster
        /// admin, since an embedded engine is single-process/single-writer by
        /// construction).
        fn cluster_ctl(&self) -> super::cluster_ctl::PyClusterCtlOps {
            super::cluster_ctl::PyClusterCtlOps {
                registry: self.registry.clone(),
                authority: self.authority.clone(),
            }
        }

        /// Thin accessor onto the `modality` domain surface (Wave 1 lane
        /// fleshes out `crates/medulla-pyengine/src/modality.rs`'s `#[pymethods]`
        /// block; this accessor's shape never needs to change for that).
        fn modality(&self) -> super::modality::PyModalityOps {
            super::modality::PyModalityOps {
                registry: self.registry.clone(),
                authority: self.authority.clone(),
            }
        }

        /// Thin accessor onto the `longtail` domain surface (Wave 1 lane
        /// fleshes out `crates/medulla-pyengine/src/longtail.rs`'s `#[pymethods]`
        /// block; this accessor's shape never needs to change for that).
        fn longtail(&self) -> super::longtail::PyLongtailOps {
            super::longtail::PyLongtailOps {
                registry: self.registry.clone(),
                authority: self.authority.clone(),
            }
        }
    }

    /// The engine's method catalog as JSON (MEDULLA-CONTRACT-R057): every method row,
    /// every registered scope and the catalog digest, computed from the descriptor
    /// rows. Consumers bind their served operations to this instead of wheel files.
    #[pyfunction]
    fn method_catalog() -> String {
        medulla_capabilities::catalog::catalog_json()
    }

    /// Turn a refusal text of `crate::machine` into the `ValueError` its caller raises.
    fn value_error(text: String) -> PyErr {
        pyo3::exceptions::PyValueError::new_err(text)
    }

    /// `machine_key_ref(kind, raw)`: the anchor id and key text of one normalized key, as JSON.
    #[pyfunction]
    fn machine_key_ref(kind: &str, raw: &str) -> PyResult<String> {
        crate::machine::machine_key_ref(kind, raw).map_err(value_error)
    }

    /// `machine_normalize_key(kind, raw)`: `{kind, value}` as JSON, or `ValueError`.
    #[pyfunction]
    fn machine_normalize_key(kind: &str, raw: &str) -> PyResult<String> {
        crate::machine::machine_normalize_key(kind, raw).map_err(value_error)
    }

    /// `machine_iri(tenant, keys_json)`: `{iri, tier, key}` of the best valid key, as JSON.
    #[pyfunction]
    fn machine_iri(tenant: &str, keys_json: &str) -> PyResult<String> {
        crate::machine::machine_iri(tenant, keys_json).map_err(value_error)
    }

    /// `machine_lifecycle_derive(state, facts_json)`: `{event}` as JSON.
    #[pyfunction]
    fn machine_lifecycle_derive(state: &str, facts_json: &str) -> PyResult<String> {
        crate::machine::machine_lifecycle_derive(state, facts_json).map_err(value_error)
    }

    /// `machine_lifecycle_apply(state, event, facts_json)`: `{state, edge_id}` as JSON, or a
    /// `ValueError` carrying the `TRANSITION_REFUSED` detail.
    #[pyfunction]
    fn machine_lifecycle_apply(state: &str, event: &str, facts_json: &str) -> PyResult<String> {
        crate::machine::machine_lifecycle_apply(state, event, facts_json).map_err(value_error)
    }

    /// `normalize_hosts_file(yaml)`: the canonical JSON of the normalized hosts file, or a
    /// `ValueError` carrying the `HOSTS_FILE_INVALID` record.
    #[pyfunction]
    fn normalize_hosts_file(yaml: &str) -> PyResult<String> {
        crate::machine::normalize_hosts_file(yaml).map_err(value_error)
    }

    /// `machine_hosts_digest(yaml)`: the digest of the normalized hosts file.
    #[pyfunction]
    fn machine_hosts_digest(yaml: &str) -> PyResult<String> {
        crate::machine::machine_hosts_digest(yaml).map_err(value_error)
    }

    /// `canonical_digest(text)`: `sha256:` and the lower-case hex digest of the text.
    #[pyfunction]
    fn canonical_digest(text: &str) -> String {
        crate::machine::canonical_digest(text)
    }

    /// `machine_canonical_json(records_json)`: the canonical JSON of an inventory record set.
    #[pyfunction]
    fn machine_canonical_json(records_json: &str) -> PyResult<String> {
        crate::machine::machine_canonical_json(records_json).map_err(value_error)
    }

    /// `machine_check_shapes(records_json)`: the canonical record set when it passes the machine
    /// shapes, else a `ValueError` naming the entity and the constraint.
    #[pyfunction]
    fn machine_check_shapes(records_json: &str) -> PyResult<String> {
        crate::machine::machine_check_shapes(records_json).map_err(value_error)
    }

    /// `machine_host_entity(tenant, host_json, state)`: the `Machine` entity of one normalized host.
    #[pyfunction]
    fn machine_host_entity(tenant: &str, host_json: &str, state: &str) -> PyResult<String> {
        crate::machine::machine_host_entity(tenant, host_json, state).map_err(value_error)
    }

    /// `machine_component_ids(machine_iri, kind, parts_json)`: the part ids as a JSON list.
    #[pyfunction]
    fn machine_component_ids(machine_iri: &str, kind: &str, parts_json: &str) -> PyResult<String> {
        crate::machine::machine_component_ids(machine_iri, kind, parts_json).map_err(value_error)
    }

    /// `machine_probe_id(machine_iri, probe_kind, probe_digest)`: the id of one probe snapshot.
    #[pyfunction]
    fn machine_probe_id(machine_iri: &str, probe_kind: &str, probe_digest: &str) -> String {
        crate::machine::machine_probe_id(machine_iri, probe_kind, probe_digest)
    }

    /// `machine_transition_id(machine_iri, edge_id, evidence_digest)`: the id of one record.
    #[pyfunction]
    fn machine_transition_id(machine_iri: &str, edge_id: &str, evidence_digest: &str) -> String {
        crate::machine::machine_transition_id(machine_iri, edge_id, evidence_digest)
    }

    #[pymodule]
    fn engine(m: &Bound<'_, PyModule>) -> PyResult<()> {
        m.add_function(wrap_pyfunction!(method_catalog, m)?)?;
        m.add_function(wrap_pyfunction!(machine_key_ref, m)?)?;
        m.add_function(wrap_pyfunction!(machine_normalize_key, m)?)?;
        m.add_function(wrap_pyfunction!(machine_iri, m)?)?;
        m.add_function(wrap_pyfunction!(machine_lifecycle_derive, m)?)?;
        m.add_function(wrap_pyfunction!(machine_lifecycle_apply, m)?)?;
        m.add_function(wrap_pyfunction!(normalize_hosts_file, m)?)?;
        m.add_function(wrap_pyfunction!(machine_hosts_digest, m)?)?;
        m.add_function(wrap_pyfunction!(canonical_digest, m)?)?;
        m.add_function(wrap_pyfunction!(machine_canonical_json, m)?)?;
        m.add_function(wrap_pyfunction!(machine_check_shapes, m)?)?;
        m.add_function(wrap_pyfunction!(machine_host_entity, m)?)?;
        m.add_function(wrap_pyfunction!(machine_component_ids, m)?)?;
        m.add_function(wrap_pyfunction!(machine_probe_id, m)?)?;
        m.add_function(wrap_pyfunction!(machine_transition_id, m)?)?;
        m.add_class::<PyEngine>()?;
        m.add_class::<crate::graph_ops::PyGraphOpsOps>()?;
        m.add_class::<crate::query::PyQueryOps>()?;
        m.add_class::<crate::txn::PyTxnOps>()?;
        m.add_class::<crate::finance::PyFinanceOps>()?;
        m.add_class::<crate::datascience::PyDatascienceOps>()?;
        m.add_class::<crate::mining::PyMiningOps>()?;
        m.add_class::<crate::graphlearn::PyGraphlearnOps>()?;
        m.add_class::<crate::pipeline::PyPipelineOps>()?;
        m.add_class::<crate::timeseries::PyTimeseriesOps>()?;
        m.add_class::<crate::blob::PyBlobOps>()?;
        m.add_class::<crate::kv::PyKvOps>()?;
        m.add_class::<crate::rdf::PyRdfOps>()?;
        m.add_class::<crate::streaming::PyStreamingOps>()?;
        m.add_class::<crate::broker::PyBrokerOps>()?;
        m.add_class::<crate::channels::PyChannelsOps>()?;
        m.add_class::<crate::jobs::PyJobsOps>()?;
        m.add_class::<crate::statechart::PyStatechartOps>()?;
        m.add_class::<crate::wasm_udf::PyWasmUdfOps>()?;
        m.add_class::<crate::sqlite_file::PySqliteFileOps>()?;
        m.add_class::<crate::identity::PyIdentityOps>()?;
        m.add_class::<crate::rbac::PyRbacOps>()?;
        m.add_class::<crate::admin_ctl::PyAdminCtlOps>()?;
        m.add_class::<crate::cluster_ctl::PyClusterCtlOps>()?;
        m.add_class::<crate::modality::PyModalityOps>()?;
        m.add_class::<crate::longtail::PyLongtailOps>()?;
        // Discovery marker, mirroring crates/medulla-numeric's `__kernel__` — lets a
        // caller (and `tests/test_engine_smoke.py`) confirm it imported the
        // real compiled binding rather than some other `engine` module.
        m.add("__engine__", "medulla-pyengine")?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    // Pure-Rust tests against the medulla-core layer this binding wraps — NOT
    // through pyo3. `extension-module` mode configures pyo3 to be dlopen'd BY
    // Python rather than embedding libpython, so a `cfg(test)` binary built
    // with the `python` feature cannot `Python::with_gil` here (the same
    // reason `crates/medulla-numeric` tests only its pure `linalg`/`reductions`
    // layer this way). The pyo3-layer proof is the maturin-built wheel +
    // `tests/test_engine_smoke.py`, mirroring
    // `crates/medulla-numeric/tests/test_kernel_parity.py`. The RLS contract's own
    // pure-Rust proof lives in `authority.rs`'s own `#[cfg(test)]` module
    // (also reachable without the `python` feature, same reasoning).
    use super::*;

    #[test]
    fn add_and_get_round_trip() {
        let registry = new_registry();
        create_graph(&registry, "kg").unwrap();
        let core = resolve_core(&registry, "kg").unwrap();
        let payload = vec![0x81, 0xa1, b'k', 0x01]; // msgpack {"k":1}; opaque to this layer
        core.add_node("n1".to_string(), payload.clone());
        assert_eq!(core.get_node_properties("n1"), Some(payload));
        assert!(core.has_node("n1"));
        // The 12 engine-created nodes `create_graph` seeds (the served
        // lifecycle's seeding, replicated) + `n1` — the same accounting the
        // served `NodeCount` carries.
        assert_eq!(core.node_count(), 13);
    }

    #[test]
    fn fresh_graph_seeds_the_engine_created_nodes() {
        // A fresh graph is never pristine: the served CreateGraph lifecycle
        // seeds 3 catalog asset nodes + 8 catalog stored-query nodes + 1
        // named-graph marker. The embedded `create_graph` replicates the same
        // node set, so a parity `NodeCount` agrees across both transports.
        let registry = new_registry();
        create_graph(&registry, "kg").unwrap();
        let core = resolve_core(&registry, "kg").unwrap();
        assert_eq!(core.node_count(), 12);
        // The catalog emitter's graph-registration asset (R108.3): subject + class.
        assert!(core.has_node("<urn:medulla:asset:graph:kg>"));
        assert!(core.has_node(
            "<https://knuckles-team.github.io/ontology/catalog#KnowledgeGraph>"
        ));
        // The `cat:Asset` parent typing (R108.6): the object node the served
        // write path materializes for the asset subject's class.
        assert!(core.has_node("<https://knuckles-team.github.io/ontology/catalog#Asset>"));
        // The catalog stored queries (R108.17): one registered query's version
        // node and head node (the full set is the four registered queries).
        assert!(core.has_node("stored_query:catalog.critical_gaps:1"));
        assert!(core.has_node("stored_query_head:catalog.critical_gaps"));
        // The named-graph marker (kg-native-rdf-sparql).
        assert!(core.has_node("__named_graph__:kg"));
    }

    #[test]
    fn missing_graph_errors() {
        let registry = new_registry();
        assert_eq!(
            resolve_core(&registry, "nope").err().as_deref(),
            Some("INVALID_ARGUMENT: graph 'nope' not found"),
        );
    }

    #[test]
    fn duplicate_graph_name_errors() {
        let registry = new_registry();
        create_graph(&registry, "kg").unwrap();
        assert_eq!(
            create_graph(&registry, "kg").unwrap_err(),
            "INVALID_ARGUMENT: Graph 'kg' already exists",
        );
        // __commons__ is pre-created by GraphRegistry::new(); creating it
        // again is the same "already exists" error the wire dispatch surfaces.
        assert!(create_graph(&registry, "__commons__").is_err());
    }
}
