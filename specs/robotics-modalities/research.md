# MEDULLA-ROBOTICS-MODALITIES research

Governing spec: [spec.md](spec.md). Questions asked before writing the
rows, and the evidence found in the repositories at the revision this
spec lands on (2026-12-11).

## Which seam carries a new modality?

The engine's modality seam is the `ModalityContract` trait with its
`to_rowset` conversion, and the modality registry resolves descriptors
at start. A new data modality implements the contract and registers a
descriptor; it never adds a parallel row format. The geospatial family
established the vocabulary pattern this family follows for classes and
shapes.

## Which store owns time-stamped series and joins?

`SeriesStore` (time-partitioned, redb-backed) owns series reads;
`asof_join_backward` with a tolerance owns interval joins. Clock
alignment and the scan time join reuse both; neither adds a store.

## Which transport carries live robot topics?

The workspace already carries a ROS 2 transport seam: the `ros2-bridge`
feature tunnels topics over a websocket bridge and the `ros2-dds` feature
speaks DDS in pure Rust, with a third leg linking the real C DDS stack
where a toolchain exists. Recording ingestion and live topic dispatch
ride this seam; the family adds no transport.

## Which surface admits device batches?

The served `SourceIngest` Records route admits batches, binds a checkpoint
and replays by batch digest (MEDULLA-UNIFIED-DATA-PLANE-R711). The
device-batch row reuses that surface; the gateway side runs the
connector SDK's source-adapter lifecycle (SCION-SOURCE-INGEST-R001), and
a phone gateway's device identity and transport ride the device
connector (CONN-ADB-MANAGER-R002).

## Grounding

- Modality seam: `crates/medulla-modality/src/contract.rs:232` (`ModalityContract`) and `:246` (`to_rowset`).
- Modality registry: `crates/medulla-modality/src/registry.rs:78` (`register_modality`) and `:55` (descriptor type).
- Evidence addressing: `crates/medulla-modality/src/artifact.rs:339` (`EvidenceAddress`).
- Existing multi-rate alignment: `crates/medulla-tsdb/src/query.rs:387` (`sensor_fuse`), the common-clock fusion R008 reuses.
- 2D transforms only: `crates/medulla-geo/src/registry.rs:35` (`Affine`); no 3D rigid transform or quaternion type exists in `crates/medulla-geo`.
- Time-series store: `crates/medulla-tsdb/src/store.rs:908` (`SeriesStore`); joins: `crates/medulla-tsdb/src/query.rs:187` (`asof_join_backward`).
- ROS 2 transport: `crates/medulla-wire-msg/src/ros2_bridge.rs:1` and the features at root `Cargo.toml:1101` (`ros2-bridge`) and `:1113` (`ros2-dds`).
- Records surface: `crates/medulla-server-graph/src/dispatch/graph_pipeline/native_routes.rs:520` (`route_source_ingestion_or_resources`, the served `SourceIngest` route; `crates/medulla-server-request-context/src/batch_compile/canonical.rs:797` only lists the method in a lowering match); row MEDULLA-UNIFIED-DATA-PLANE-R711.
- Write guard: `crates/medulla-server-batch-compile/src/icv_guard.rs:286` (`CoreIcvGuard::check_graph`) and `:1084` (`compiled_policy`).
- Vocabulary pattern: `crates/medulla-core/ontology/geospatial-v1.ttl:1` and the catalog import; row MEDULLA-GEOSPATIAL-R001.
- Modality rows this family extends: MEDULLA-FEDERATED-QUERY-R721.
- Device connector: CONN-ADB-MANAGER-R002 (the adb transport, validated and bounded).
- Source-adapter lifecycle: SCION-SOURCE-INGEST-R001 (stages, checkpoints, bounded pages).
- CAD frame sources: CONN-BLENDER-CONNECTOR-R002 (the proxied served surface) and CONN-CRAFT-SUITE-API-R004 (the native content contract).

## World-model class

Questions asked before the world-model rows (R017 to R024): what does the
class of joint-embedding predictive world models over panoramic imagery
consume and produce, how is it used for control, and what must a database
hold and a runtime serve for it. The numbers below are working figures
for the class; a measurement on this platform replaces each of them.

### What the image-level members of the class are

- They learn dense features of one image by predicting, in latent space,
  the features of the same physical directions seen from another
  orientation. A masked student view and an unmasked slowly-updated
  target view are encoded by two copies of one transformer encoder; a
  predictor fills the hidden positions. No pixel is reconstructed.
- Input: an equirectangular RGB panorama, 2:1, resampled to 256 x 512 for
  the student and 384 x 768 for the target; patches of 16 give a 16 x 32
  token grid (512 tokens). The student view is rotated by a random 3D
  rotation known to the trainer; the rotation, not an estimated depth,
  aligns student tokens to target directions.
- Masking on the sphere: rectangles of whole patches, one per quadrant of
  the grid, with the hidden and visible tokens each weighted by the solid
  angle they cover (proportional to the sine of the colatitude), and the
  longitude axis treated as periodic.
- Output: a dense feature grid of 16 x 32 x 1024 values per image (about
  1 MiB at half precision, 2 MiB at 32-bit); only patch tokens are used
  downstream; heads for segmentation, depth, normals, restoration and
  retrieval are trained on the frozen encoder. The target encoder and the
  predictor are discarded at inference.
- It has no video, no inertial or joint input, no action input and no
  planner. It is a perception encoder, and the whole of its output is a
  per-frame tensor grid.
- Training data: tens of thousands of panoramas (one pass over about
  85 thousand), referenced by a manifest of image paths with content
  hashes, trained on one node with one to eight accelerators in
  bfloat16, with deterministic seeds and a resumable checkpoint.
- Runtime: a tensor framework with attention, rotary position encoding,
  layer normalisation, gated or plain MLPs, bilinear grid sampling with
  circular padding for training, and gather. Weights are released as a
  plain tensor checkpoint of about 300 million parameters (roughly
  0.6 GB at half precision); no portable graph export is provided.
  Encoder inference at 512 tokens costs about 0.3 teraflop per image;
  GPU memory for inference is a few gigabytes.

### What the action-conditioned members add

- A video encoder over tubelets of frames (tens of frames at a low frame
  rate, 4 Hz is typical for manipulation data) produces a latent per
  frame or tubelet; a second predictor, conditioned on the sequence of
  actions and proprioceptive states, predicts the next latent states
  autoregressively with block-causal attention. The action is a short
  vector, for manipulation the end-effector pose delta plus gripper
  state (width 7 is typical). Training uses tens to hundreds of hours of
  unlabeled robot video first, then a small amount of action-labeled
  data (tens of hours) for the predictor.
- Planning is model-predictive control in latent space. A sampler
  (typically the cross-entropy method) proposes a population of action
  sequences over a short horizon (about 1 to 8 steps), the predictor
  rolls each out, the energy of a rollout is the L1 or cosine distance
  between its predicted latent and the latent of a goal image (or a
  weighted sum over steps), the best sequences refit the sampler, and
  after a few iterations the first action or the first few actions
  execute before replanning. A planning cycle is therefore hundreds of
  predictor passes plus one encoder pass of the current observation and
  one of the goal.
- Consequence for a database: the data are token grids per frame and
  tubelet, action vectors per step, predicted token grids per rollout
  step, scalar energies, and the realised outcomes that score them.

### Consequences for the engine (measured against this repository)

- Storage volume. A 16 x 32 x 1024 half-precision grid is 1 MiB per
  frame: 30 MiB per second at 30 Hz, about 108 GB per hour per camera,
  and 14 GB per hour at 4 Hz. Retaining every grid at video rate is not
  the design: the latent record keeps the grid for a bounded window and
  keeps tile-pooled vectors (at most 4096 wide, the maintained index
  ceiling) with product-quantised codes for search (R019.2). Eight
  bytes of code per 128 dimensions makes 64 bytes per 1024-wide tile
  vector, 32 KiB per frame.
- Element types. The tensor modality stores only 32 and 64 bit floats,
  32 and 64 bit integers and bytes (`crates/medulla-tensor/src/tensor.rs:14`).
  Half-precision and 8-bit storage is a prerequisite (R019.1).
- Compute. Encoding a frame is about 0.3 teraflop. A host without AVX2
  runs a few tens of gigaflops per core, so a CPU encoder takes seconds
  per frame there; the encoder belongs on an accelerator or a remote
  tensor endpoint, while predictors, heads and cost networks of a few
  tens of millions of parameters fit the CPU runtime (MEDULLA-MODEL-SERVING).
  A planning cycle of 256 candidates over a horizon of 8 is about 2000
  predictor passes and is accelerator work for any non-trivial predictor.
- Alignment. Camera, inertial, joint and action streams run at different
  rates and clocks; the engine already aligns multi-rate series to a
  declared grid with a validity mask (`Op::SensorAlign`) and estimates
  clock offset and drift (R008). The episode (R018) composes them.
- Geometry. Rotations are unit quaternions in the scene graph
  (`crates/medulla-graph-core/src/scene.rs:85`) and the frame tree of R006;
  great-circle distance exists for WGS84 points only
  (`crates/medulla-geo/src/geodesic.rs:33`). Direction, solid-angle and
  tile re-addressing on the unit sphere do not exist (R017.1).
- Provenance. Every latent must name the weights and the input that made
  it; the engine has an experimental trained-model class
  (`MEDULLA-DATAPLAT-VOCAB-R004.4`) and no registry of weights (see the
  model-serving research).
- Honest limit. An image-level encoder predicts features of views, not
  the consequence of actions. A store that holds its latents can support
  surprise queries only once a predictor of the action-conditioned kind
  supplies predictions; R020 to R022 are written for that class and are
  exercised with fixtures until such a model is registered.

### Grounding for the world-model rows

- Image artifacts and regions: `crates/medulla-image/src/image.rs:33` and `:69`; the contract impl `crates/medulla-image/src/contract.rs:60`.
- Tensor type and blob codec: `crates/medulla-tensor/src/tensor.rs:14` and `:131`; `crates/medulla-tensor/src/blob.rs:21`; store `crates/medulla-tensor/src/store.rs:57`.
- Aligned reads: `crates/medulla-exec/src/exec.rs:1328`, `crates/medulla-tsdb/src/fusion.rs:170`, `crates/medulla-tensor/src/fusion.rs:46`.
- Trajectory store: `crates/medulla-graph-core/src/graph/core_trajectory.rs:100`.
- Index limits: `crates/medulla-index-types/src/embedding.rs:26` (16384 generic) and `:32` (4096 maintained); search `crates/medulla-ann/src/hnsw.rs:263`; product-quantised index `crates/medulla-ann/src/ivfpq.rs:112`.
- Series, change points: `crates/medulla-tsdb/src/store.rs:908`, `crates/medulla-tsdb/src/changepoint.rs:34`.
- Lake snapshots and table log: `crates/medulla-lake/src/snapshot.rs:115`, `crates/medulla-lake/src/iceberg.rs`.
- Sandboxed functions: `crates/medulla-wasm/src/lib.rs:167` and `:305`.
- Decisions: `crates/medulla-handler-decide/src/decide/stat_decide.rs:87`.
- Change stream and ROS 2 transport: `crates/medulla-server-cdc/src/cdc.rs`, `crates/medulla-wire-msg/src/ros2_bridge.rs:1`.

## Assumptions

- A-1: The modality contract is the one door a new data modality enters. Status: resolved-by-fact `crates/medulla-modality/src/contract.rs:232`. Decision: every robotics modality implements `ModalityContract` and registers a descriptor; no parallel row format.
- A-2: The Records surface admits device batches with a batch digest and checkpoint. Status: resolved-by-fact `crates/medulla-server-graph/src/dispatch/graph_pipeline/native_routes.rs:520`. Decision: R009 reuses the surface and its digest rule; no new ingest route.
- A-3: The two connector repos the direction names for serial streams and pin maps do not exist in the organization. Status: decided D-3. Decision: record the gap (Gap sweep, non-goals); specify the store boundary and the contracts only; the device-side rows are filed when the owner repos exist.
- A-4: The ROS 2 transport features exist and carry topics without a new transport. Status: resolved-by-fact `Cargo.toml:1101`. Decision: recording ingestion and live dispatch ride the bridge and the DDS leg; the family adds no transport code.

- A-5: Latents are tensors with provenance and are not graph properties. Status: resolved-by-fact `crates/medulla-tensor/src/blob.rs:21`. Decision: R019 stores the grid as a content-addressed tensor blob and the record holds the references.
- A-6: The maintained index ceiling is 4096 dimensions. Status: resolved-by-fact `crates/medulla-index-types/src/embedding.rs:32`. Decision: R019.2 pools a token grid to per-tile vectors within the ceiling; the full grid stays a blob and wider vectors stay on the exact path.
- A-7: No model of the action-conditioned kind is registered at this base. Status: decided D-10. Decision: R020 to R022 are specified for the class and tested with fixtures; no row claims a particular model's accuracy.
- A-8: The served door owns approval and effect. Status: resolved-by-fact `ARBORA-OPS-R009` (one invoke pipeline for authority, effect and audit). Decision: R022 records a proposal and links a receipt; it adds no execution.

## Gap sweep

- crud: MEDULLA-ROBOTICS-MODALITIES-R001, MEDULLA-ROBOTICS-MODALITIES-R004, MEDULLA-ROBOTICS-MODALITIES-R009 own create; MEDULLA-ROBOTICS-MODALITIES-R003 and MEDULLA-ROBOTICS-MODALITIES-R005 own read; deletion and retention are out of this family — blobs are immutable and retention is a later family's question.
- consumers: MEDULLA-ROBOTICS-MODALITIES-R009 (device gateways through the connector SDK), MEDULLA-ROBOTICS-MODALITIES-R006 (CAD frame sources through the design-tool connectors); served reads over these modalities are a later arbora lane.
- config: MEDULLA-ROBOTICS-MODALITIES-R008 (the alignment uncertainty bound) and MEDULLA-ROBOTICS-MODALITIES-R010 (the boot memory bound) name the family's two settings; every other bound is a benchmark key, not a knob.
- docs: n/a: spec.md, plan.md, data-model.md and quickstart.md document the family; the implementation lane's user docs follow the row.
- observability: n/a: the family adds no runtime path to observe beyond the engine's existing telemetry; every budget is a benchmark key in thresholds.json.
- security-privacy: MEDULLA-ROBOTICS-MODALITIES-R009 (device identity binding and resend conflict) and MEDULLA-ROBOTICS-MODALITIES-R007 (the write guard rejects records that break the shapes).
- performance: MEDULLA-ROBOTICS-MODALITIES-R002, MEDULLA-ROBOTICS-MODALITIES-R006 and MEDULLA-ROBOTICS-MODALITIES-R009 carry the family's binding budgets (radius query, pose query, batch admit).
- deploy: MEDULLA-ROBOTICS-MODALITIES-R010 (the `robot-profile` build and its boot bound).
- non-goals: n/a: device I/O and serial capture belong to the connectors, served operations and admission to arbora, the robot control loop to neither repo, and the pin-map and stream joins of the two connector repos that do not exist yet are recorded as gaps, not rows.

## Contradictions

- same-repo: none found; the modality rows (MEDULLA-FEDERATED-QUERY-R721 family) own the seam this family extends, the geospatial module owns places and the media families own image and video artifacts — none is redeclared here.
- cross-repo-index: none found; no row of another repository declares a robotics class, a frame tree or a device-batch rule.
- constitution: none found; every row names a budget and a benchmark, and no row adds a crate.
- ecosystem-boundaries: none found; medulla owns storage, query and reasoning, device I/O belongs to the connectors, and the transport contracts belong to the connector SDK.

## Decisions

- D-1: The frame tree lands in `crates/medulla-geo` (the crate that owns CRS transforms and spatial types, whose 2D `Affine` the new 3D rigid-transform type sits beside), not in `medulla-modality` and not as a new crate.
- D-2: Clock alignment lands in `crates/medulla-tsdb` (the crate that owns series and asof joins), not in `medulla-stream`; alignment reads committed series and never rewrites them.
- D-3: The direction names connector repos for serial capture and pin maps that do not exist in the organization (checked 2026-12-11 against the organization's repository list); their rows are filed when those repos exist, and this family specifies only the store boundary plus the seam contracts.
- D-5: A transform sample is stale when the query time lies outside the stamped samples of a frame; the engine never extrapolates and ships no staleness knob. Rejected: a max-age setting with an invented default — no robot's rate is known at this base, and a refused extrapolation is honest.
- D-6: The robot profile bounds resident memory at boot only (R010). The per-operation budgets of R001 (512 MiB per document) and R002 (1 GiB per indexed scan) exceed the profile's 256 MiB bound, so a profile that ingests whole point-cloud documents would breach it; the profile therefore receives point clouds only as bounded device batches (R009, 4 MiB) and does not build scan indexes. Rejected: raising the profile bound, which defeats the small-gateway purpose.
- D-7: R001 commits the blob first and the typed rows second. The blob is content-addressed, so a failure between the two leaves an unreferenced blob that a re-ingest of the same document reuses and the blob store's unreferenced-blob sweep may collect; no typed row is visible without its blob. An expected digest is an optional input of the ingest call: when supplied, a mismatch refuses POINT_BLOB_DIGEST_MISMATCH before any row is written, and when absent the engine computes the digest and records it. Rejected: a two-phase commit across the two stores (neither store offers one).
- D-8: "Dispatch" in R004 means admit-and-route: the reader splits the recording into topics by its message index and hands each topic's byte ranges to its owning store without decoding payloads in the recording step; decoding and indexing run at the owning store's own rates (R005's replay rate for series, R001's tile rate for point clouds) after admission. The 5000 ms budget bounds admit-and-route only. Rejected: relaxing the budget to cover decoding (it would hide the per-store rates, which the other rows already budget).
- D-4: Every benchmark is a new key in `crates/medulla-plan/benches/thresholds.json` with the baseline recorded on first run, the pattern the federated-query rows established.

- D-9: The engine records action proposals and never executes them. Rejected: an engine-side actuation method behind a feature — the served door already owns approval, effect and audit in one pipeline, and a second path to a robot is a second place to forget a safety check.
- D-10: The world-model prediction rows (R020 to R022) are specified for the action-conditioned class and tested with fixtures. Rejected: waiting for a registered model — the data model is what lets a model be evaluated, and the fixture tests prove it without one.
- D-11: Latent grids are retained for a bounded window and tile-pooled vectors are kept for search. Rejected: indexing every token of every frame — 512 vectors per frame at 30 Hz is 15360 vectors per second per camera.
- D-12: Element types F16, Bf16 and I8 land in the existing tensor crate with a versioned blob tag. Rejected: storing half-precision tensors as byte tensors with the type in a side field — the type would be invisible to slice, reduce and the planner.
- D-13: The sphere kernel lands in `crates/medulla-geo`, beside the great-circle distance and the quaternion-bearing frame types it composes. Rejected: a new crate (crate limits) and `medulla-image` (geometry is not image decoding).
- D-15: The robotics module registers as `core:robotics@1` with shapes `core:robotics-shapes@1`. Rejected: one module per class family — one catalog import line keeps the load gate simple.
- D-16: Cubemap faces order `px nx py ny pz nz` and tile grids are closed lists. Rejected: free-form grids — a grid that does not divide the image has no tile addresses.
- D-17: R019.1 adds only the scaled 8-bit type because MEDULLA-FEDERATED-QUERY-R763 and R764 own the half types. Rejected: a second half-precision definition — two tags for one type would never compare equal.
- D-18: The latent, rollout and cost modules live in `crates/medulla-exec`, which already composes the graph, tensor, series and sandbox crates. Rejected: placing the rollout module in the graph crate — it would depend on the sandbox crate.
- D-19: A proposal records an envelope breach as a verdict and refuses only delivery. Rejected: refusing the record — the breach itself is the evidence the door needs.
- D-20: R011 and R012 (embedding-space sequences) stay beside R020 (per-tile latent predictions): the first scores a vector sequence in a declared space, the second a token grid on a panorama. Rejected: merging them — the keys and metrics differ.
- D-14: Training manifests split by episode. Rejected: splitting by frame — neighbouring frames of one episode are near-duplicates and a frame split leaks the test set into training.

## Alternatives

- A second blob store for scans and recordings. Rejected: the served blob layer is content-addressed and immutable; a second store would fork the evidence spine.
- Per-topic parsing code in the recording reader. Rejected: the topic-to-store map is data; code per topic does not scale with the robot's sensor count.
- A new crate for the frame tree. Rejected: the constitution's crate limits; `medulla-geo` owns the transform types the tree needs.
- Guessing a CRS when a scan declares none. Rejected: a refused join is honest; a guessed frame is a silent wrong answer.
- Recording ingestion depending on clock alignment. Rejected: alignment reads the series recordings produce; the dependency would be a cycle (research R-2).

- Treating a latent grid as a vector column of the semantic index. Rejected: 512 x 1024 values per row exceeds the maintained width and loses the tile structure the direction queries need.
- A separate time-series for every latent channel. Rejected: the channels are one tensor; the series carries the scalar error and gap signals only.
- Computing prediction error at query time. Rejected: the error is a function of two immutable records, so storing it once makes surprise queries scans of a series instead of recomputation.

## Review

- Author: the rq-specs lane authoring agent
- Reviewer: independent review agent (not the author), 2026-12-17
- R-1: The first draft placed the frame tree in `medulla-modality`; the rigid-transform types it needs live in `medulla-geo`. The location holds, but the premise does not: `medulla-geo` holds only the 2D `Affine` and CRS transforms (`registry.rs:35`), no 3D rigid or quaternion type. R006 and D-1 now say the type is new. Closed by: MEDULLA-ROBOTICS-MODALITIES-R006 and decided D-1
- R-2: The first draft made recordings (R004) depend on clock alignment (R008); alignment reads the series recordings produce, so the pair would form a cycle. Closed by: MEDULLA-ROBOTICS-MODALITIES-R008
- R-3: The first draft cited the two nonexistent connector repos in `Depends:` clauses, which cannot resolve. Closed by: decided D-3
- R-4: Stale cites. R009 and Grounding put the Records route at `crates/medulla-server-request-context/src/batch_compile/canonical.rs:797`; that file does not exist (the match listing lives in `medulla-server-request-context`, and the route is `route_source_ingestion_or_resources`, `native_routes.rs:520`). R007 cited `icv_guard.rs:273` and `:914`, which are a constructor line and a closing brace (`check_graph` is at 286, `compiled_policy` at 1084). The ROS 2 features sit at `Cargo.toml:1101` and `:1113`, not 1083 (`sparql-service`) and 1095; `SeriesStore` is at `store.rs:908`. All corrected. Closed by: MEDULLA-ROBOTICS-MODALITIES-R009
- R-5: R008 specified clock alignment as a new capability, but `sensor_fuse` (`crates/medulla-tsdb/src/query.rs:387`) already aligns heterogeneous multi-rate streams, blob references included, to one clock with a tolerance and a gap rule. The row now reuses it and scopes the new work to offset, drift and the uncertainty stamp. Closed by: MEDULLA-ROBOTICS-MODALITIES-R008
- R-6: R008 listed CLOCK_ALIGNMENT_UNBOUNDED and CLOCK_SKEW_EXCEEDS_BOUND for the same event, "uncertainty above the bound", and the matrix omitted the second. The row now defines each code and the matrix names both. Closed by: MEDULLA-ROBOTICS-MODALITIES-R008
- R-7: R002 said every admitted scan carries an index, while R001 budgets 2000 ms for a 10 M-point ingest and R002 budgets 30 s for the index build; both cannot hold at admission, and POINT_SCAN_NOT_INDEXED would be unreachable. The index now builds after admission and an early query refuses. Closed by: MEDULLA-ROBOTICS-MODALITIES-R002
- R-8: R006 refused FRAME_TRANSFORM_STALE with no definition of stale, and FRAME_POSE_AMBIGUOUS was missing from the Outcome. Closed by: decided D-5
- R-9: R009 dispatches records "through the typed paths of R004" but depended only on the stream row R711. Depends now lists R004 (R004 depends on R001 and R006, so no cycle). Closed by: MEDULLA-ROBOTICS-MODALITIES-R009
- R-10: R003 listed the scan blob address as a join key, but `asof_join_backward` takes `Point` values (`ts` and numbers) and returns timestamps and one value. The row now keeps the blob address in the caller's index. Closed by: MEDULLA-ROBOTICS-MODALITIES-R003
- R-11: R010 promised the profile's "resident memory stays within the named bound" at 256 MiB, but R001 budgets 512 MiB per document and R002 1 GiB per indexed scan, and R009 lists point clouds among the profile's streams. The row now says "at boot". Closed by: decided D-6
- R-12: R009's authz cell said the row grants no access although INGEST_DEVICE_UNKNOWN is an identity boundary; the cell now cites it. Closed by: MEDULLA-ROBOTICS-MODALITIES-R009
- R-13: R001's partial-failure cell says a parse failure "leaves nothing behind", but the blob goes to the served blob store and the typed rows to the rowset path, two stores with no named two-phase rule, so a failure after the blob write leaves an orphan blob. POINT_BLOB_DIGEST_MISMATCH also assumes the caller supplies an expected digest, which the row never says. Closed by: decided D-7
- R-14: R004 promises a 1 GiB recording dispatched in 5000 ms at 256 MiB per topic, yet R005 requires 50 MiB/s replay throughput and R001 2 s per 10 M-point tile; ingest of 1 GiB in 5 s needs about 205 MiB/s, four times the replay rate, with no row saying where that bandwidth comes from. The budget is plausible only if "dispatch" means indexing the topics without decoding, which no row states. Closed by: decided D-8
- R-10: The action proposal had an age but no machine, no check of the sequence against its own envelope, and named a read-only decision path as the place it lands. It is now one explicit machine (Proposed, Applied, Expired, Superseded, Withdrawn), the recorder stores an envelope verdict, a revoked model withdraws its proposals, and a separate write stores the record. Closed by: MEDULLA-ROBOTICS-MODALITIES-R022
- R-11: Several shapes placed code in crates that cannot depend on what it needs (the sphere kernel on the scene graph, the episode module on the graph crate, the latent module on the model-serving crate). The sphere kernel now takes a plain quaternion, and the episode and latent glue sits in the executor layer that already composes the lower crates. Closed by: MEDULLA-ROBOTICS-MODALITIES-R019
- R-12: The tensor row asked to bump a codec version tag that does not exist; the blob codec's first byte is the element type and an unknown tag already refuses. The row now adds tags and relies on that refusal. Closed by: MEDULLA-ROBOTICS-MODALITIES-R019.1
- R-13: The robot profile row omitted two dependencies and left the tile index in or out unstated. It now lists them and excludes the tile index so latents stay on the exact path. Closed by: MEDULLA-ROBOTICS-MODALITIES-R010.1
