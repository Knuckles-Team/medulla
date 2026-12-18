# MEDULLA-MODEL-SERVING — Model artifacts and native inference

Owner: medulla. Cross-repo IDs (seams, filed in this repo's
[contracts/](contracts/)): an arbora row not yet filed (the served door's model
registry entry for a tensor endpoint) and a scion-sdk row not yet filed
(the tensor transport of the connector SDK). Served callers: an arbora row not yet filed
(the served inference operation) consumes the engine method of R006.
Public provenance: the owner direction of 2026-12-18 that the engine
support robotics workloads built on learned world models, and the question
of whether the platform can deploy neural networks of that class.

## Delivery mapping

Component: Model artifacts and the native inference runtime.
Part: eg.model — Model serving

Depends-on: the trained-model vocabulary class
(MEDULLA-DATAPLAT-VOCAB-R004.4), the tensor modality and its blob codec,
the served blob store, the tensor backend seam and the tiered cache
(`medulla-kvcache`), the engine method router, and the modality contract.
Extends: the data-platform vocabulary module with the artifact and run
classes; the capability matrix with one method.
Code: the implementation lanes follow this spec; this lane files the rows.
The runtime is one new crate behind the `model-inference` feature; every
other row reuses an existing store or surface.

## User Scenarios & Testing

### User Story 1 - An operator registers and verifies a model (Priority: P1)

As an operator of a robot fleet, I need a model to be a versioned,
verifiable fact with its weights, signatures and preprocessing declared, so
that the engine serves only a model whose bytes it has checked, every
output names the weights that made it, and a revoked model stops serving.

**Acceptance Scenarios**:

1. **Given** a weight set and a declared signature, **When** the artifact is registered and verified, **Then** it becomes Verified only when every weight digest matches, and an Active artifact is the only one that serves.
2. **Given** an Active artifact, **When** it is deprecated or revoked, **Then** new runs are refused and earlier run records still name it.

### User Story 2 - A robot host runs small models locally, without a wide instruction set (Priority: P1)

As a robot engineer on a gateway host, I need predictors, heads and cost
networks to run inside the engine on a CPU that lacks the newest vector
instructions, with a deadline I can rely on, so that a control loop never
waits on a model that cannot meet its deadline.

**Acceptance Scenarios**:

1. **Given** a supported graph, **When** a control-class request runs, **Then** it returns the declared outputs within the deadline, or is refused at admission with a reason before it starts.
2. **Given** a host with the wide kernels masked off, **When** the runtime starts, **Then** it runs the fixture graph on the scalar and SSE4.2 paths with outputs inside tolerance.
3. **Given** a repeated input, **When** the same artifact runs it, **Then** the cached output returns marked as cached.

### User Story 3 - A large model runs where it fits (Priority: P2)

As a platform owner, I need a model of hundreds of millions of parameters
to run on an accelerator when one is present and on a remote tensor
endpoint when the host is too small, with the engine refusing a result that
does not match the pinned artifact, so that the same method serves every
placement honestly.

**Acceptance Scenarios**:

1. **Given** an accelerator-preferred artifact and no device, **When** a run arrives, **Then** it falls back to the CPU and the run record names the CPU.
2. **Given** an artifact whose class names a tensor endpoint, **When** the endpoint reports another digest, **Then** the run is refused.

### Edge Cases

- A graph with an operator outside the supported subset is refused when
  its artifact is registered, never at the first request.
- An artifact that is not Active never serves, whatever its weights hold.
- A control request that cannot meet its deadline under current load is
  refused at admission, never accepted and run late.
- A cached output is never returned to a tenant other than the one that
  produced the input.
- A tensor of an element type the engine does not know is refused, never
  reinterpreted.

## Competency questions

1. Which model version produced this stored latent, from which frame, on
   which device, in how many milliseconds? (run records)
2. Which artifacts are Active, and which weights does each hold?
   (artifact record)
3. Which runs fell back from the accelerator to the CPU last week?
   (run records)
4. Which models can this host run within a 50 ms deadline? (cost
   estimate against class)

## Requirements

- **FR-001** (rows `MEDULLA-MODEL-SERVING-R001`): a model is a versioned artifact with
  verified weights, declared signatures and an explicit lifecycle.
- **FR-002** (rows `MEDULLA-MODEL-SERVING-R002`, `MEDULLA-MODEL-SERVING-R004`): small models run natively on
  a baseline CPU with cost-based admission, batching, residency and an
  output cache.
- **FR-003** (rows `MEDULLA-MODEL-SERVING-R003`, `MEDULLA-MODEL-SERVING-R007`): large models run on an
  accelerator or a remote tensor endpoint under the same method, with
  fallback and digest pinning.
- **FR-004** (rows `MEDULLA-MODEL-SERVING-R005`, `MEDULLA-MODEL-SERVING-R006`): every run is a recorded
  fact and the engine exposes one method, behind a feature.

## Success Criteria

- **SC-001** (rows `MEDULLA-MODEL-SERVING-R001`, `MEDULLA-MODEL-SERVING-R002`, `MEDULLA-MODEL-SERVING-R004`, `MEDULLA-MODEL-SERVING-R005`, `MEDULLA-MODEL-SERVING-R006`): the bound
  tests pass for every row, each benchmark key carries a recorded
  baseline before its lane lands, and a build without `model-inference`
  links no inference code.
- **SC-002** (rows `MEDULLA-MODEL-SERVING-R003`, `MEDULLA-MODEL-SERVING-R007`): a fixture accelerator and a
  fixture endpoint each return outputs that agree with the CPU reference
  within tolerance, and a digest mismatch is refused.

## Assumptions

- The tensor modality is the one value type models consume and produce;
  the engine adds no second tensor format.
- Weights are open-format files (graph and tensor files); the engine
  never executes arbitrary code from a weight file.
- Accelerator and remote placements are optional; the default build links
  neither.
- Served operations over inference, their admission and approval belong to
  the served door; this family specifies the engine method only.

## Why a new spec

Searched the existing specs for model hosting, inference and a model
registry: the data-platform vocabulary (`MEDULLA-DATAPLAT-VOCAB-R004.4`)
declares the trained-model class but no weights, signature or lifecycle;
the voice specs and providers (speech recognition and synthesis) own their
own request contracts and provider seams, not a general artifact or runtime;
the federated-query and decision specs own embeddings, ranking and the
learning pipeline over graph features, not neural graph execution; the
robotics family (MEDULLA-ROBOTICS-MODALITIES) consumes models and owns no
registry. No existing spec owns the registry, the runtime or the method;
this spec is the owner. The robotics family cites its rows instead of
duplicating them.

## Scope and interfaces

Owned: the model artifact record and lifecycle, the CPU runtime and its
operator subset, the accelerator class and fallback, the admission queue
with batching, residency and cache, the run record, the engine method and
the remote provider seam. Cited, not re-specified: the tensor modality and
its element types (MEDULLA-ROBOTICS-MODALITIES-R019.1), the latent record
(MEDULLA-ROBOTICS-MODALITIES-R019), the served registry entry
(an arbora row not yet filed) and the SDK tensor transport
(a scion-sdk row not yet filed). Non-goals: training, serving
operations and admission (arbora), the transport itself (scion-sdk), a
general-purpose graph compiler, and the control loop of any robot.

## Traceability

| Label | Rows | Design section | Test file |
|---|---|---|---|
| FR-001 | `MEDULLA-MODEL-SERVING-R001` | plan.md Phase 1: Design | `tests/test_model_artifact.py` |
| FR-002 | `MEDULLA-MODEL-SERVING-R002`, `MEDULLA-MODEL-SERVING-R004` | plan.md Phase 1: Design | `tests/test_model_inference_cpu.py`, `tests/test_model_admission.py` |
| FR-003 | `MEDULLA-MODEL-SERVING-R003`, `MEDULLA-MODEL-SERVING-R007` | plan.md Phase 1: Design | `tests/test_model_inference_accel.py`, `tests/test_model_endpoint_provider.py` |
| FR-004 | `MEDULLA-MODEL-SERVING-R005`, `MEDULLA-MODEL-SERVING-R006` | plan.md Phase 1: Design | `tests/test_model_run_record.py`, `tests/test_model_infer_method.py` |
