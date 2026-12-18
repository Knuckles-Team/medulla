# MEDULLA-ROBOTICS-MODALITIES — Implementation plan

Governing spec: [spec.md](spec.md). Rows: [requirements.md](requirements.md).

## Summary

Robotics data modalities make the engine the multi-modal database for
robots and sensors: point clouds land as typed modalities with spatial
indexes and geo/time joins, robot recordings (MCAP, ROS 2 bag) dispatch
each topic to its owning store, coordinate frames become a time-stamped
graph queryable as "pose of A in B at t", sensor clocks align multi-rate
streams to one timeline with refusal when the uncertainty exceeds a
bound, device batches enter through the served ingest surface with
device identity and idempotent resend, and a `robot-profile` build fits a
small gateway host within a named memory bound. Every row reuses an
existing store, contract seam or surface; no row adds a crate.

## Technical Context

- **Language/Version**: Rust (the engine's stable toolchain line); Python
  for the bound tests.
- **Primary Dependencies**: the workspace's own crates only —
  `medulla-modality`, `medulla-tsdb`, `medulla-stream`, `medulla-geo`,
  `medulla-video`, `medulla-server-blob`, `medulla-server-api`,
  `medulla-core` (ontology). No new external dependency: the four point
  formats are parsed by a new pure-Rust reader inside the modality crate;
  MCAP and ROS 2 bag readers follow the same rule; live topics ride the
  existing `ros2-bridge`/`ros2-dds` transport features.
- **Storage**: the existing stores — graph (frame tree, vocabulary
  records), `SeriesStore` (clock samples, IMU, odometry), the served blob
  layer (scan and recording documents), the modality rowsets. No second
  store anywhere in this family.
- **Testing**: pytest bound tests per row (planned names in
  [test-spec.md](test-spec.md)); the core-closed ontology gate stays
  green with the robotics module loaded; benchmark baselines recorded in
  `crates/medulla-plan/benches/thresholds.json`.
- **Target Platform**: single-node engine; the `robot-profile` build
  targets a small gateway host (the owner's ESP32-class direction gates
  the device side, not this repo — the profile is an engine build).
- **Project Type**: a library-plus-server engine extension; additive
  modules and one vocabulary module.
- **Performance Goals**: every row names its latency, memory and
  throughput budgets (the constitution's budget rule); the family's
  binding goals are the pose query (p99 5 ms), the radius query (p99
  50 ms) and the batch admit (p99 100 ms).
- **Constraints**: specs only in this lane — no code, no benchmark run;
  the implementation lanes follow after the release. Cargo is not run on
  the authoring host.
- **Scale/Scope**: 10 M-point scans, 1 GiB recordings, 100 000 stamped
  transforms, 1000 queued device batches per gateway — the scales the
  budgets name.

## Constitution Check

- R-I (native Rust, crate limits): every module lands inside an existing
  crate; the family adds no crate.
- R-II (deadlines): every served path names its budget and refusal; no
  row waits on an unbounded call.
- R-III (budgets and benchmark per row): every row carries `Budget:` and
  `Benchmark:` clauses naming a `thresholds.json` key.
- The core-closed ontology gate: the robotics module places every class
  under a core or BFO parent, one home per class, no repeated local name.

## Project Structure

This family's layout (all paths inside existing crates or the ontology
directory):

```text
crates/medulla-modality/src/pointcloud/     # R001-R003: reader, index, joins
crates/medulla-modality/src/recording.rs    # R004-R005: MCAP/ROS 2 bag reader, replay
crates/medulla-geo/src/frames.rs            # R006: frame graph, pose walk
crates/medulla-core/ontology/robotics-v1.ttl        # R007: vocabulary
crates/medulla-core/ontology/robotics-v1.shapes.ttl # R007: shapes
crates/medulla-tsdb/src/align.rs            # R008: clock alignment
root Cargo.toml: robot-profile feature      # R010, R010.1: footprint
crates/medulla-image/src/pano.rs            # R017: projection, tile grid
crates/medulla-geo/src/sphere.rs            # R017.1: direction and tile kernel
crates/medulla-tsdb/src/episode.rs          # R018, R018.1: episode, trajectory view
crates/medulla-tensor/src/latent.rs         # R019, R019.2, R020: latent records, pooling, scoring
crates/medulla-tensor/src/tensor.rs         # R019.1: element types (extended)
crates/medulla-graph-core/src/graph/rollout.rs  # R021, R021.1, R022: rollout, cycle, proposal
crates/medulla-lake/src/manifest.rs         # R024: training manifests
specs/robotics-modalities/contracts/        # the two cross-repo seams
```

## Phase 0: Research

Unknowns resolved before writing the rows (each answer is in
[research.md](research.md)):

- Which seam carries a new modality: the `ModalityContract` trait and the
  modality registry (answered — Grounding).
- Which store owns time-stamped series and joins: `SeriesStore` and
  `asof_join_backward` (answered — Grounding).
- Which transport carries live ROS 2 topics: the `ros2-bridge`/`ros2-dds`
  features (answered — Grounding).
- Which surface admits device batches: the served `SourceIngest` Records
  route (answered — MEDULLA-UNIFIED-DATA-PLANE-R711).
- Which model class the world-model rows serve, and at what shapes, rates
  and costs (answered — research.md, World-model class).
- Which element types and index widths a latent needs (answered —
  research.md, World-model class: half precision, token grids of 1024
  channels, an index width of 4096 maintained).
- Where the actuation boundary lies (answered — research.md, Decisions
  D-9: the engine records proposals, the served door and the connector
  execute).
- Which repos own the device side, the pin maps and the molecule sources
  named by the direction: two of the three do not exist yet (answered —
  research.md, Gap sweep).

## Phase 1: Design

- **Owner.** medulla owns every row: the modality, the indexes, the joins,
  the frame tree, the alignment path, the store boundary of device batches
  and the profile build. Device I/O stays with the connectors, the
  transport contracts with the connector SDK, the served door with arbora.
- **Cohesion.** One family, six capabilities, each row one capability;
  the vocabulary module (R007) is the family's single declaring home for
  its classes.
- **Dependency direction.** Rows depend downward only: recordings (R004)
  depend on the point-cloud modality (R001) and the frame tree (R006);
  replay (R005) on recordings; the store boundary (R009) on the Records
  surface. No row depends on a served operation or a connector.
- **Interface depth.** None new — every module implements an existing
  seam (`ModalityContract`, `SeriesStore`, the Records route, the
  ontology catalog) or sits inside an existing crate; the family adds no
  public trait.
- **Special cases.** Staleness and uncertainty are refusals, never
  silent guesses: a stale transform refuses, an over-bound alignment
  refuses, an undeclared CRS refuses the join. Empty windows and empty
  scans answer empty, not errors.
- **State.** Durable state lives in the existing stores; the frame graph
  and the recording records are graph data; no row adds a state file.
- **Environment.** One named setting per bound (the alignment
  uncertainty bound, the boot memory bound); settings, never literals.

World-model rows (R017 to R024, R007.1, R010.1):

- **Owner.** medulla owns the data: panoramas, episodes, latents, error
  series, rollouts, proposals, manifests and lineage. The model runtime
  and registry are MEDULLA-MODEL-SERVING. The served reads, the approval
  and the actuation effect are arbora's; the actuator port and the
  panoramic source are scion-sdk's.
- **Cohesion.** Rows that change together sit together: R017 and R017.1
  in the image and geometry crates, R019 to R020 on the latent record,
  R021 to R022 on the planning records. Streams (R023) and lineage
  (R024) change for other reasons and stay in their own modules.
- **Dependency direction.** Planning records depend on latents, latents
  on episodes and panoramas, episodes on recordings and alignment. The
  engine's proposal depends on nothing that executes; the effect receipt
  arrives from outside through the contract.
- **Interface depth.** None new beyond the contract seams; every module
  implements the modality contract, the series store or the trajectory
  store. A new abstraction names two call sites or does not exist.
- **Special cases.** Gaps, pending predictions and stale proposals are
  states, never silent defaults. A latent never reshapes to fit.
- **State.** Durable state lives in existing stores. The proposal
  lifecycle is recorded as facts with a closed set of states in the
  served door's machine; the engine adds no flag.
- **Environment.** The latent working-set bound, the lane policies and
  the metric choice are settings of a specified feature, never literals.

## Phase 2: Task approach

Tasks land producer-first: the point-cloud modality (R001) before its
index (R002) and joins (R003); the frame tree (R006) before recordings
(R004) and the vocabulary (R007); the store boundary (R009) after the
Records surface it rides is confirmed in place. Each task lands its row's
bound tests from [test-spec.md](test-spec.md) with the row.

## Complexity Tracking

No row bypasses a constitution principle. The family adds no crate, no
second store, no parallel row format and no suppression.

## Build contract

- Spec gates on every commit that touches this suite: the pipelines
  `spec` hook (spec-standard, plan-conformance, contract-coverage) with
  `PIPELINES_SPEC_ID_INDEX` set.
- Bound tests for the landed rows (static tier — no engine build):
  `pytest tests/test_robotics_panorama.py tests/test_robotics_sphere.py tests/test_robotics_episode.py tests/test_robotics_trajectory_view.py tests/test_robotics_latent.py tests/test_robotics_tensor_types.py tests/test_robotics_latent_index.py tests/test_robotics_prediction_error.py tests/test_robotics_rollout.py tests/test_robotics_cost_udf.py tests/test_robotics_action_proposal.py tests/test_robotics_stream_lane.py tests/test_robotics_manifest.py tests/test_robotics_pointcloud.py tests/test_robotics_pointcloud_index.py tests/test_robotics_geo_joins.py tests/test_robotics_recording.py tests/test_robotics_replay.py tests/test_robotics_frames.py tests/test_robotics_ontology.py tests/test_robotics_shapes.py tests/test_robotics_clocks.py tests/test_robotics_edge_ingest.py tests/test_robotics_profile.py -v`.
- Core-closed ontology gate: `pytest tests/test_core_ontology_closed.py -v`
  stays green with the robotics module loaded.
- Rust is never compiled in the spec lane; the CI jobs judge the build.

## Production caller chain

The served ingest and query surfaces are the production entry points:
a client call reaches the served method, the method resolves the
modality descriptor or the frame graph, and the existing store writes or
reads. The chain per row is named in its `Caller chain:` clause; the
family adds no background worker and no scheduled path.

### Withdrawn verification evidence

- `MEDULLA-ROBOTICS-MODALITIES-R001`: The row was named by a commit that filed or progressed it without landing the proof its tests name; acceptance stays open until those planned tests are written and bound.

## Cross-repo seams

- Edge device ingest — the device gateway batches robot streams over the source-adapter lifecycle and the served Records surface, with device identity and idempotent resend — provider scion-sdk `SCION-SOURCE-INGEST-R001`, provider adb-manager `CONN-ADB-MANAGER-R002`; consumer medulla `MEDULLA-ROBOTICS-MODALITIES-R009` — [contracts/edge-device-ingest.md](contracts/edge-device-ingest.md)
- CAD frame source — a design tool's frame anchors enter the frame tree as stamped transforms — provider blender-connector `CONN-BLENDER-CONNECTOR-R002`, provider craft-suite-api `CONN-CRAFT-SUITE-API-R004`; consumer medulla `MEDULLA-ROBOTICS-MODALITIES-R006` — [contracts/cad-frame-source.md](contracts/cad-frame-source.md)

- Panoramic episode source — the gateway batches a panoramic camera, depth, inertial, joint and action streams with projection metadata and per-sensor clock samples — provider scion-sdk `a scion-sdk row not yet filed`; consumer medulla `MEDULLA-ROBOTICS-MODALITIES-R018` — [contracts/panoramic-episode-source.md](contracts/panoramic-episode-source.md)
- Governed robot actuation — the engine records the action proposal and the served door gates, executes and receipts it through the actuator port — provider arbora `an arbora row not yet filed`, provider scion-sdk `a scion-sdk row not yet filed`; consumer medulla `MEDULLA-ROBOTICS-MODALITIES-R022` — [contracts/governed-robot-actuation.md](contracts/governed-robot-actuation.md)

Seam filing: the device-side capture rows (serial capture, pin maps) are
filed in their owning connector repos when those repos exist; the two
connector repos this direction names for streams and pin maps do not
exist yet (research.md, Gap sweep), so nothing in this repo waits on
them. The consumption rows are cited here, never duplicated.

### Amendments

### 2026-12-18 — world-model data (R017 to R024, R007.1, R010.1)

Added the data side of robotics over 360-degree imagery with learned
world models: panoramic modality and sphere kernel, episodes, latent
states with half-precision types and a tile index, prediction error,
rollouts and cost functions, action proposals, the robot-rate lane,
training manifests and lineage, and the profile and vocabulary
extensions. The model registry and inference runtime live in the new
MEDULLA-MODEL-SERVING spec because no existing spec owns them. Research:
[research.md](research.md), World-model class. No row executes an action.

### 2026-12-18 — exact decisions (hardening)

- Panorama grids are a closed list and cubemap faces a fixed order: rejected free-form grids because a grid that does not divide the image has no tile addresses.
- The module id is `core:robotics@1`: rejected a module per family because one import line keeps the load gate simple.
- Latent, rollout and cost modules sit in `crates/medulla-exec`: rejected the graph crate because it would depend on the sandbox crate.
- Only the scaled 8-bit tensor type is added here: rejected a second half-precision definition because the federated-query rows own it.
- A proposal records an envelope breach and refuses delivery only: rejected refusing the record because the breach is the evidence the door needs.
- LAS and LAZ parsing uses the `las` crate pinned `=0.11.3`: rejected a hand-written LAS reader because LAZ decompression is a separate format.
