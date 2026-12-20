# MEDULLA-MODEL-SERVING research

Governing spec: [spec.md](spec.md). Questions asked before writing the
rows, and the evidence found in the repositories at the revision this spec
lands on (2026-12-18).

## What model hosting does the engine have today?

The engine hosts two speech models as optional providers behind their own
features: a recognition provider over a native recognition library and a
synthesis provider over a portable graph runtime. Both are excluded from
the default build so a lean build links no inference dependency. The
synthesis provider's manifest records that the runtime's prebuilt binary
assumes an AVX2 baseline that several hosts of the fleet predate, and
records the durable alternative: a runtime built from source with every
instruction-set-gated option off, or a runtime loaded at start from a
caller-provided library. The tensor crate has a backend seam with a real
accelerator backend behind an opt-in feature, but only an element-wise
entry. A learning pipeline exists over graph features and is pure Rust with
no neural graph execution. No model registry, no tensor signature and no
inference method exist.

## Model classes and costs

Working figures for the class of learned perception encoders and world-model
predictors (a measurement on this platform replaces each):

- An image encoder of about 300 million parameters over a 16 x 32 token grid
  costs about 0.3 teraflop per image and needs about 0.6 GB of weights at
  half precision. On a CPU without AVX2 (a few tens of gigaflops per
  core) that is seconds per image; on an accelerator it is tens of
  milliseconds.
- An action-conditioned predictor of a few hundred million parameters costs
  on the order of 0.1 to 1 teraflop per rollout step at full token counts;
  a planning cycle of 256 candidates over 8 steps repeats that about 2000
  times and is accelerator work. Predictors, heads and cost networks of a
  few tens of millions of parameters over tens of tokens cost a few
  gigaflops and fit a CPU runtime inside a 400 ms deadline.
- Released weights of this class are plain tensor checkpoints; a portable
  graph export must be produced by the operator, and its operators
  (attention, rotary position encoding, layer normalisation, bilinear grid
  sampling) must be inside the runtime's declared subset or the artifact is
  refused at registration (R002).

## Grounding

- Speech synthesis provider and its no-AVX2 build path, which carries the pinned `ort =2.0.0-rc.15` that the accelerator row reuses: `crates/medulla-tts-piper/Cargo.toml:44`, `:55` and `crates/medulla-tts-piper/src/lib.rs:1` (the crate is deleted by `MEDULLA-PUBLIC-ENGINE-CONTRACT-R085.7`, after which the pin moves to `crates/medulla-infer/Cargo.toml`).
- Speech recognition provider: `crates/medulla-asr-whisper/src/lib.rs:1` and the method arm `crates/medulla-server-router/src/dispatch/router/control_plane.rs:889`.
- Tensor type and backend seam: `crates/medulla-tensor/src/tensor.rs:14`, `crates/medulla-tensor/src/gpu.rs:67`.
- Tiered byte-budgeted cache: `crates/medulla-kvcache/src/tiered.rs:1`.
- Trained-model vocabulary class: `MEDULLA-DATAPLAT-VOCAB-R004.4` in `crates/medulla-core/ontology/data_platform-v1.ttl`.
- Embedding provider precedent for a modality-specific endpoint: `crates/medulla-server-ops/src/api/ingest/embedder.rs:103`.
- Sandboxed function runtime: `crates/medulla-wasm/src/lib.rs:167`.
- Baseline build flags: `.cargo/config.toml:1` (the wide-instruction target is opt-in because the fleet is heterogeneous).

## Assumptions

- A-1: A model artifact is a fact of the engine's store. Status: resolved-by-fact `crates/medulla-core/ontology/data_platform-v1.ttl:1`. Decision: R001 extends the trained-model class with the artifact record.
- A-2: Providers stay behind features and out of the lean build. Status: resolved-by-fact `crates/medulla-tts-piper/Cargo.toml:44`. Decision: `model-inference` follows the same rule.
- A-3: The served door owns the endpoint registry. Status: decided D-4. Decision: R007 consumes the registry entry through the contract.

## Gap sweep

- crud: MEDULLA-MODEL-SERVING-R001 owns create, verify and revoke; MEDULLA-MODEL-SERVING-R002 to MEDULLA-MODEL-SERVING-R006 own run; deletion of weights is out — blobs follow the blob store's retention.
- consumers: n/a: the consumers are rows of other specs and each names this spec in its own Depends clause; they are the latent records of the robotics family, the served inference operation of the door, and the embedding and speech providers (they may adopt the artifact record).
- config: MEDULLA-MODEL-SERVING-R004 names the resident-bytes bound, the batch waits and the queue depth.
- docs: n/a: spec.md, plan.md and data-model.md document the family; the implementation lane's user docs follow the row.
- observability: MEDULLA-MODEL-SERVING-R005 records every run; latency series follow from the run record.
- security-privacy: MEDULLA-MODEL-SERVING-R006 enforces the permission and tenant check; MEDULLA-MODEL-SERVING-R004 scopes the cache by tenant; MEDULLA-MODEL-SERVING-R007 keeps endpoint credentials out of the artifact.
- performance: MEDULLA-MODEL-SERVING-R002, MEDULLA-MODEL-SERVING-R004 and MEDULLA-MODEL-SERVING-R006 carry the binding budgets.
- deploy: MEDULLA-MODEL-SERVING-R003 and MEDULLA-MODEL-SERVING-R007 are opt-in placements; the default build links neither.
- non-goals: n/a: training, served operations and the transport belong to other owners (spec.md, Scope and interfaces).

## Contradictions

- same-repo: none found; the voice specs own their providers' request contracts and the data-platform vocabulary owns only the class name.
- cross-repo-index: none found; no row of another repository declares an artifact record or an inference method.
- constitution: none found; every row names a budget and a benchmark and the one new crate is justified in plan.md.
- ecosystem-boundaries: none found; the engine owns facts and the runtime, the door owns serving and approval, the SDK owns the transport.

## Decisions

- D-1: One new crate, `medulla-infer`, behind `model-inference`. Rejected: putting the runtime in the tensor crate — it would pull an optional dependency into a crate that must stay free of C dependencies.
- D-2: The runtime's operator subset is declared and checked at registration. Rejected: discovering an unsupported operator at the first request — a robot control loop cannot learn that at run time.
- D-3: Admission uses a cost estimate against the latency class. Rejected: accept and run late — a late control action is worse than a refused one.
- D-4: The endpoint registry is the served door's model registry. Rejected: a second registry in the engine — one registry is one place to rotate credentials and set capacity.
- D-5: One method, `Method::Infer`. Rejected: one method per model kind — the artifact signature already says what it takes.

- D-6: The CPU runtime is `tract-onnx =0.23.12`, pure Rust with runtime kernel detection and a portable fallback, so no AVX2 is assumed and no target-cpu flag is set. Rejected: a hand-written operator interpreter on the f64 numeric kernels — it doubles memory for f32 weights and re-implements 32 operators.
- D-7: The artifact is one ONNX graph (opset 13 to 21, default domain, no `Loop`, `If` or `Scan`) plus optional safetensors files that supply initializers by name. Rejected: accepting PyTorch pickle or zip checkpoints — loading one executes arbitrary code.
- D-8: The accelerator path is `ort =2.0.0-rc.15` with `load-dynamic` and the CUDA execution provider found through `ORT_DYLIB_PATH` (feature `model-inference-device`). Rejected: extending the tensor backend trait in `crates/medulla-tensor/src/gpu.rs` (the gap note's option) — its f64 elementwise entry cannot carry half-precision matrix multiply, and a second backend inside the tensor crate adds a C dependency to a crate that must stay free of one.
- D-9: Model digests are SHA-256 of raw file bytes. Rejected: the tensor store's content hash — it is a 128-bit FNV, not collision resistant.
- D-10: Three latency classes (control, interactive, bulk) each with a fixed batch and wait. Rejected: one global batcher — batching a control request behind a bulk request breaks its deadline.

## Alternatives

- Linking a prebuilt runtime in the default build. Rejected: it assumes AVX2 and would crash hosts that predate it.
- Running models inside the sandboxed function runtime. Rejected: it has no tensor operators and a fuel model sized for small functions, not matrix work.
- Storing weights as graph properties. Rejected: weights are large immutable blobs; the blob store deduplicates and verifies them.


## Review

- Author: the rq-specs lane authoring agent
- Reviewer: independent review agent (not the author), 2026-12-18
- R-1: The accelerator row called the backend change a small extension, but the existing elementwise entry takes f64 slices and cannot carry half-precision matrix multiply or attention. The row now names the trait change and keeps the elementwise entry unchanged. Closed by: MEDULLA-MODEL-SERVING-R003
- R-2: The CPU budget of one billion multiply-adds in 60 ms exceeded what one core without AVX2 can do, the row re-implemented dense kernels (the numeric crate's kernels are f64 and cannot serve f32 weights, so the row now adopts a pure-Rust graph runtime), and it duplicated the admission refusal of the queue row. The budget is now 400 ms on one core, the row reuses the numeric crate's dense kernels, and admission belongs to the queue row only. Closed by: MEDULLA-MODEL-SERVING-R002
- R-3: The artifact row's verify budget (1 GiB at 250 MiB/s in 4 s) was arithmetically impossible, residency eviction was owned by two rows, and the endpoint row made a second registry the home of model identity. The budget is 5 s, the queue row owns eviction, and the endpoint is named by the artifact record. Closed by: MEDULLA-MODEL-SERVING-R001
