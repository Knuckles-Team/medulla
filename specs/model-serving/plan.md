# MEDULLA-MODEL-SERVING — Implementation plan

Governing spec: [spec.md](spec.md). Rows: [requirements.md](requirements.md).

## Summary

The engine gains neural-model hosting as data and as a runtime: a model
artifact is a versioned, verified record with declared signatures; a native
CPU runtime executes a defined operator subset on a baseline x86-64 host
without AVX2; an accelerator class and a remote tensor endpoint extend the
same method to large models; every run is a recorded fact; and one engine
method exposes it all behind the `model-inference` feature. The runtime is
one new crate; the registry, the records and the method reuse the blob
store, the mutation gateway, the router and the tensor modality.

## Technical Context

- **Language/Version**: Rust (the engine's stable toolchain line); Python
  for the bound tests.
- **Primary Dependencies**: the workspace's tensor, blob, kvcache and
  router crates; an optional external-runtime backend on the pattern of
  the speech synthesis provider, never linked in the default build.
- **Storage**: the served blob store for weights, graph facts for
  artifacts and run records, the tiered cache for outputs.
- **Testing**: pytest bound tests per row (planned names in
  [test-spec.md](test-spec.md)); benchmark baselines in
  `crates/medulla-plan/benches/thresholds.json`.
- **Target Platform**: single-node engine; the robot profile carries the
  small-graph class; accelerator and remote classes are opt-in.
- **Project Type**: a library-plus-server engine extension; one new crate.
- **Performance Goals**: control-class queueing at most 2 ms; a one-billion
  multiply-add graph in 400 ms on one core on the baseline host; method overhead at most
  1 ms.
- **Constraints**: specs only in this lane; Cargo is not run on the
  authoring host.
- **Scale/Scope**: artifacts up to a few hundred million parameters; a
  resident set bounded by one named setting.

## Constitution Check

- R-I (native Rust, the only fact store): the artifact and run records are
  facts in the engine's store; no second registry exists. Pass.
- R-II (every wait has a deadline): every queue is bounded per class and
  every endpoint call carries and enforces a deadline. Pass.
- R-III (budgets and benchmark per row): every row carries `Budget:` and
  `Benchmark:` clauses naming a `thresholds.json` key. Pass.
- R-IV (crates small and layered): one new leaf crate `medulla-infer`
  above the tensor crate and below the router; it is added to the crate
  split manifest with its layer in the first task, and holds no handler
  logic. Pass, with the manifest entry as a precondition.

## Project Structure

```text
crates/medulla-infer/src/registry.rs     # R001: artifact record, lifecycle machine
crates/medulla-infer/src/runtime/        # R002: graph reader, kernels, cost estimate
crates/medulla-infer/src/accel.rs        # R003: execution class, fallback
crates/medulla-infer/src/admission.rs    # R004: classes, batching, residency, cache
crates/medulla-infer/src/record.rs       # R005: run record
crates/medulla-infer/src/provider.rs     # R007: remote tensor endpoint provider
crates/medulla-infer/src/device.rs       # R003: the dynamically loaded accelerator provider (the tensor backend trait stays unchanged)
crates/medulla-server-router/src/dispatch/router/control_plane.rs  # R006: Method::Infer arm
crates/medulla-capabilities/src/domains/compute.rs                 # R006: capability entry
specs/model-serving/contracts/           # the cross-repo seam
```

## Phase 0: Research

Unknowns resolved before writing the rows (each answer is in
[research.md](research.md)):

- What the engine already runs: a speech synthesis provider over an
  external runtime and a speech recognition provider, both behind features
  (answered — Grounding).
- Whether the default hosts can run a prebuilt runtime: the synthesis
  provider's documentation records that the prebuilt binary assumes AVX2
  and a no-AVX2 build path exists (answered — Grounding).
- What a world-model class needs from a runtime: shapes, costs and
  precisions (answered — research.md, Model classes and costs).
- Where the registry of endpoints lives: the served door's model registry
  (answered — Cross-repo seams).

## Phase 1: Design

- **Owner.** medulla owns the artifact facts, the runtime and the engine
  method. The served operation, approval and endpoint registry are
  arbora's; the tensor transport is scion-sdk's.
- **Cohesion.** Artifact, run record and method change together with the
  runtime and live in `medulla-infer`; the tensor types change with the
  tensor crate and stay there.
- **Dependency direction.** `medulla-infer` depends on the tensor crate,
  the blob store interface and the types crate; the router depends on
  `medulla-infer`, never the reverse. The accelerator entry points live in
  the tensor backend seam, below both.
- **Interface depth.** One `provider` trait with two implementations (the
  local runtime and the remote endpoint), named by their call sites
  `crates/medulla-infer/src/runtime/` and `crates/medulla-infer/src/provider.rs`.
- **Special cases.** An unsupported operator, an unavailable device and a
  digest mismatch are typed refusals, never fallbacks that change the
  result; an accelerator-preferred class is the only silent-fallback case
  and the run record names the device actually used.
- **State.** The artifact lifecycle is the explicit machine
  `ModelArtifactMachine` with named states, events and legal edges.
- **Environment.** The resident-bytes bound, the batch waits and the queue
  depth are named settings of the feature, never literals.

## Phase 2: Task approach

Producer first: the crate manifest entry and the artifact record (R001),
then the runtime (R002), the accelerator class (R003) and the admission
queue (R004), then the run record (R005) and the method (R006), and the
remote provider (R007) last. Each task lands its row's bound tests.

### Rejected alternatives (one sentence each)

- A hand-written operator interpreter: rejected for `tract-onnx =0.23.12` (pure Rust, run-time kernel detection with portable fallback, no AVX2 needed) because the dense kernels in the numeric crate are f64 and a second interpreter would re-implement 32 operators.
- A trait extension of the tensor backend seam: rejected for a dynamically loaded `ort =2.0.0-rc.15` provider that is never loaded unless the operator configures an accelerator and is not linked by the CPU path because the seam is f64 elementwise and a C dependency must not enter the tensor crate.
- Accepting pickle or zip checkpoints: rejected because loading one runs code; only ONNX plus safetensors initializers register.
- One global batcher: rejected for three latency classes because a control request must never wait behind a bulk batch.
- A second endpoint registry in the engine: rejected because the served door's registry is the one place for credentials and capacity.

## Complexity Tracking

One new crate, justified by R-IV: the runtime is a separable responsibility
with its own optional dependency and must not enter the lean build. No row
bypasses another principle and no suppression is added.

## Build contract

- Spec gates on every commit that touches this suite: the pipelines `spec`
  hook (spec-standard, plan-conformance, contract-coverage).
- Bound tests: `pytest tests/test_model_artifact.py tests/test_model_inference_cpu.py tests/test_model_inference_accel.py tests/test_model_admission.py tests/test_model_run_record.py tests/test_model_infer_method.py tests/test_model_endpoint_provider.py`.
- The crate graph gate: `python3 scripts/check_crate_graph.py` accepts the
  new crate with its manifest layer.
- Rust is never compiled in the spec lane; the CI jobs judge the build.

## Production caller chain

The served door calls `Method::Infer` over the engine client; the router
arm checks the permission and calls the `medulla-infer` handler; the
handler resolves the Active artifact, admits the request, runs it locally,
on the device or on the endpoint, writes the run record and returns the
outputs. The chain per row is named in its `Caller chain:` clause.

## Cross-repo seams

- Tensor inference endpoint — a registry entry names a remote tensor service and the SDK client calls it with a deadline and a pinned artifact digest — provider arbora `an arbora row not yet filed`, provider scion-sdk `a scion-sdk row not yet filed`; consumer medulla `MEDULLA-MODEL-SERVING-R007` — [contracts/tensor-inference-endpoint.md](contracts/tensor-inference-endpoint.md)
