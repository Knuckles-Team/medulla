# MEDULLA-ROBOTICS-MODALITIES — Robotics data modalities: scans, recordings, frames and clocks

Owner: medulla. Cross-repo IDs (seams, filed in this repo's
[contracts/](contracts/)): SCION-SOURCE-INGEST-R001 (the source-adapter
lifecycle a device gateway rides), CONN-ADB-MANAGER-R002 (the device
transport surface of the gateway phone), CONN-BLENDER-CONNECTOR-R002 and
CONN-CRAFT-SUITE-API-R004 (the CAD frame sources feeding the frame tree).
Public provenance: the multi-modal database for robots and sensors — the
owner direction of 2026-12-11 that medulla becomes the storage, query and
reasoning engine for robot and sensor data, with device I/O left to the
connectors and contracts to the connector SDK.

## Delivery mapping

Component: Robotics data modalities.
Part: eg.robotics — Robotics modalities

Depends-on: the modality contract seam (`ModalityContract`), the time-series
store, the geospatial vocabulary (MEDULLA-GEOSPATIAL-R001), the served
`SourceIngest` Records surface (MEDULLA-UNIFIED-DATA-PLANE-R711) and the
ontology catalog. Every row reuses an existing store or surface; no row
adds a crate.
Extends: the catalog (`catalog-v1.ttl`) loads the new robotics vocabulary
module beside the existing vocabulary modules.
Code: the implementation lanes follow this spec; this lane files the rows.

## User Scenarios & Testing

### User Story 1 - A robot engineer lands scans and recordings (Priority: P1)

As a robot engineer pushing data off a small board (ESP32-class sensor
node, a camera, an IMU, a scanner), I need the engine to take my point
clouds, my recordings and my device batches through one door, so that my
robot's data lands typed, indexed and queryable without me writing a
storage layer.

**Acceptance Scenarios**:

1. **Given** the point-cloud modality is registered, **When** a PLY, PCD, LAS or LAZ document is ingested, **Then** it lands as one content-addressed blob plus a typed point set whose per-point attributes survive the round trip, and a format the engine does not read is refused with `POINT_FORMAT_UNSUPPORTED`.
2. **Given** a recording (MCAP or ROS 2 bag) with image, IMU, odometry, point-cloud and transform topics, **When** it is ingested, **Then** every topic lands in its owning store and one recording record links them, and an unmapped topic is refused, never silently dropped.
3. **Given** a device gateway resending a batch after a dropped link, **When** the resend arrives, **Then** the store admits it once: the same batch digest is idempotent, an over-size batch is refused, and a batch without a known device identity is refused.

### User Story 2 - An analyst queries across frames, clocks and places (Priority: P1)

As an analyst or an agent, I need to ask where a sensor was, what it saw
and when — across frames, places and sensor clocks — so that answers come
from one engine instead of being stitched from per-sensor files, and so
that an answer built on an unaligned clock or a stale transform is
refused instead of silently wrong.

**Acceptance Scenarios**:

1. **Given** a frame graph with stamped rigid transforms, **When** a pose query names two frames and a time, **Then** the engine answers the pose by walking the graph and interpolating, and refuses with `FRAME_TRANSFORM_STALE` when a sample on the path is older than the staleness bound.
2. **Given** multi-rate sensor streams with per-sensor clocks, **When** an aligned read spans them, **Then** the rows carry their alignment uncertainty, and a read whose uncertainty exceeds the declared bound is refused with `CLOCK_SKEW_EXCEEDS_BOUND`.
3. **Given** scans with declared CRS and a place window, **When** the analyst joins them to the geospatial facts, **Then** one query returns the scans at that place in that window, and a scan without a declared CRS is refused for the join, never guessed.

### User Story 3 - An operator deploys a robot gateway (Priority: P2)

As a fleet operator, I need a build that fits a small gateway host and a
footprint I can name, so that the engine runs beside the robot instead of
next to a server rack.

**Acceptance Scenarios**:

1. **Given** the `robot-profile` feature set, **When** the build is selected for the gateway host, **Then** it carries exactly the modalities, stores and query paths the profile names, and its resident memory stays within the named bound.
2. **Given** a configured memory bound, **When** the boot check finds the bound exceeded, **Then** the engine refuses to start with `PROFILE_MEMORY_BOUND_EXCEEDED` instead of degrading silently.

### Edge Cases

- A scan with zero points is an empty point set, not an error; a document
  with no parseable points is `POINT_DOCUMENT_EMPTY`.
- A recording whose transform topics stop mid-window keeps its other
  topics replayable; the frame path answers with `FRAME_PATH_MISSING`
  only for frames the tree never saw.
- A resend with the same batch digest but different content is
  `INGEST_RESEND_CONFLICT`, never a silent overwrite.
- A pose query between two frames with no stamped path is refused; the
  engine never infers a transform.
- An aligned read with no clock samples at all is `CLOCK_SAMPLES_MISSING`
  — absence of evidence is not zero skew.

## Competency questions

The vocabulary and shapes of this family are designed to answer:

1. Where was the gripper camera, in the base frame, when the distance
   sensor read under 5 cm? (frames + time series + recordings)
2. What did the scanner see at this place on this day? (scans + geospatial
   joins)
3. Which sensor clocks were aligned within 5 ms during this recording
   window, and which reads had to be refused for skew? (clock alignment)
4. Replay the gripper camera and the IMU from 10:00:00 to 10:00:30 of
   this recording. (recording replay)
5. Which device sent this batch, was it admitted once, and what did the
   gateway do between resends? (edge ingest)
6. Which frames did this CAD assembly anchor, and which robot frames do
   they join to? (CAD frame seams)

## Requirements

- **FR-001** (row `MEDULLA-ROBOTICS-MODALITIES-R001`): point-cloud
  documents land as content-addressed blobs plus typed point sets with
  per-point attributes, through the modality contract.
- **FR-002** (rows `MEDULLA-ROBOTICS-MODALITIES-R002`,
  `MEDULLA-ROBOTICS-MODALITIES-R003`): every scan carries a spatial index
  and answers bbox, radius and level-of-detail queries, and joins to
  WGS84 places and time facts.
- **FR-003** (rows `MEDULLA-ROBOTICS-MODALITIES-R004`,
  `MEDULLA-ROBOTICS-MODALITIES-R005`): recordings and live ROS 2 topic
  streams dispatch to their owning stores, and replay by time window is
  stable.
- **FR-004** (rows `MEDULLA-ROBOTICS-MODALITIES-R006`,
  `MEDULLA-ROBOTICS-MODALITIES-R007`): frames form a time-stamped graph
  queryable as "pose of A in B at t", and frames, recordings and scans
  are graph facts the shapes can constrain.
- **FR-005** (row `MEDULLA-ROBOTICS-MODALITIES-R008`): sensor clocks are
  estimated and multi-rate streams align to one timeline, with refusal
  when the uncertainty exceeds the bound.
- **FR-006** (rows `MEDULLA-ROBOTICS-MODALITIES-R009`,
  `MEDULLA-ROBOTICS-MODALITIES-R010`): device batches enter through the
  served ingest surface with device identity and idempotent resend, and
  the `robot-profile` build fits a small gateway within a named memory
  bound.

## Success Criteria

- **SC-001** (rows `MEDULLA-ROBOTICS-MODALITIES-R001` ..
  `MEDULLA-ROBOTICS-MODALITIES-R010`): the bound tests of
  [test-spec.md](test-spec.md) pass for every row, and each row's named
  benchmark key carries a recorded baseline before its implementation
  lane lands.
- **SC-002** (row `MEDULLA-ROBOTICS-MODALITIES-R007`): the core-closed
  ontology gate stays green with the robotics module loaded — one home
  per class, no repeated local name, every class reaches `bfo:0000001`.

## Assumptions

- The modality contract seam (`ModalityContract`, `to_rowset`) is the one
  door a new data modality enters through; this family adds modalities,
  never a parallel row format.
- The geospatial vocabulary owns places and WGS84; the robotics module
  references its classes and never redeclares them.
- Device I/O belongs to the connectors and the transport contracts to the
  connector SDK; medulla owns the store boundary only (the ecosystem
  boundaries standard).
- The served operations over these modalities are a later lane's work;
  this family specifies storage, query and reasoning only.

## Why a new spec

Searched the existing specs: the geospatial family owns real-world place
vocabulary but no scan, recording or frame model; the media families own
image, video and audio artifacts but no robot recording container; the
modality rows (MEDULLA-FEDERATED-QUERY-R721 family) own the contract seam
this family extends but name no robotics modality; no spec owns point
clouds, robot recordings, transform trees, sensor clocks, device batches
or a robot-gateway build. No existing spec owns this capability; this spec
is the owner.

## Scope and interfaces

Owned: the point-cloud modality and its index and joins, the recording
reader and replay, the frame tree and its shapes, the clock alignment
path, the store boundary of device batches, and the `robot-profile`
feature set. Cited, not re-specified: the modality contract seam, the
`SourceIngest` Records surface (MEDULLA-UNIFIED-DATA-PLANE-R711), the
geospatial vocabulary (MEDULLA-GEOSPATIAL-R001), the source-adapter
lifecycle (SCION-SOURCE-INGEST-R001) and the device transport surface
(CONN-ADB-MANAGER-R002). Non-goals: device I/O and serial capture
(connectors), served operations and admission (arbora), the robot
control loop itself (out of scope — medulla stores and reasons, it does
not drive the robot), and the pin-map and stream joins of the two
connector repos this direction names but which do not exist yet
(research.md, Gap sweep).

## Traceability

| Label | Rows | Design section | Test file |
|---|---|---|---|
| FR-001 | `MEDULLA-ROBOTICS-MODALITIES-R001` | plan.md Phase 1: Design | `tests/test_robotics_pointcloud.py` |
| FR-002 | `MEDULLA-ROBOTICS-MODALITIES-R002`, `MEDULLA-ROBOTICS-MODALITIES-R003` | plan.md Phase 1: Design | `tests/test_robotics_pointcloud_index.py`, `tests/test_robotics_geo_joins.py` |
| FR-003 | `MEDULLA-ROBOTICS-MODALITIES-R004`, `MEDULLA-ROBOTICS-MODALITIES-R005` | plan.md Phase 1: Design | `tests/test_robotics_recording.py`, `tests/test_robotics_replay.py` |
| FR-004 | `MEDULLA-ROBOTICS-MODALITIES-R006`, `MEDULLA-ROBOTICS-MODALITIES-R007` | plan.md Phase 1: Design | `tests/test_robotics_frames.py`, `tests/test_robotics_ontology.py`, `tests/test_robotics_shapes.py` |
| FR-005 | `MEDULLA-ROBOTICS-MODALITIES-R008` | plan.md Phase 1: Design | `tests/test_robotics_clocks.py` |
| FR-006 | `MEDULLA-ROBOTICS-MODALITIES-R009`, `MEDULLA-ROBOTICS-MODALITIES-R010` | plan.md Phase 1: Design | `tests/test_robotics_edge_ingest.py`, `tests/test_robotics_profile.py` |
