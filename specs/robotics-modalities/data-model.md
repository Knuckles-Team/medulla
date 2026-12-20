# MEDULLA-ROBOTICS-MODALITIES — Data model

Governing spec: [spec.md](spec.md). Rows: [requirements.md](requirements.md).
This family adds no store; the model below is the shape of the facts the
existing stores hold.

## Vocabulary (robotics-v1)

The module declares five record classes and their properties, each placed
under a core or BFO parent on the geospatial pattern, so OWL and SHACL
can constrain them:

- `RobotDevice` (core machine parent) — a device or gateway that produces
  recordings and batches; properties: device identity, profile, connected
  sensor set.
- `SensorClock` (core observation parent) — one sensor's clock record;
  properties: sensor, offset estimate, drift estimate, uncertainty bound.
- `CoordinateFrame` (core place-adjacent parent) — a frame of the frame
  tree; properties: parent frame, scene revision, stamped transform
  samples, staleness bound.
- `RobotRecording` (core event parent) — one recording document;
  properties: format, duration, topic map, recording window, blob address.
- `PointCloudScan` (core observation parent, SOSA-aligned like the
  geospatial `Fix`) — one scan or scan level; properties: point count,
  format, CRS, blob address, index bounds, level-of-detail set.

Properties reuse the existing spine: `:observedAt`, `:sourceRef`,
`:confidence`, `:createdBy`. The module declares no class or property
whose domain or range is `:Person`, and no parallel place, media or
machine class: `Fix`/`Track` stay geospatial's, image and video artifacts
stay the media families', machine inventory stays the machine family's.

## Frame tree (graph)

Frames are graph nodes; a stamped transform sample is a directed edge
fact `(childFrame, parentFrame)` carrying translation (metres), rotation
(unit quaternion), sample time and the staleness bound. A pose query
walks parent edges from A to B, reading the stamped samples bracketing
t; interpolation is linear on translation and slerp on rotation. The
tree is keyed by (scene revision, frame name), so two CAD scenes never
collide. No frame is ever inferred: a missing path is a refusal.

## Recordings and scans (stores)

A recording document lands as one content-addressed blob (the served blob
layer) plus a `RobotRecording` node; each topic's samples land in their
owning store — image and video through the media modality contracts, IMU
and odometry and clock samples through `SeriesStore`, point clouds
through the point-cloud modality, transforms through the frame tree. A
scan lands as one blob plus a `PointCloudScan` node with its index
bounds; each level-of-detail is a decimated point set beside the full
set. Device batches carry their device identity and batch digest on the
Records surface; the store binds identity once per device.

## Clock alignment (tsdb)

Per-sensor clock samples are series in `SeriesStore`; an alignment pass
estimates offset and drift per sensor against the common timeline and
stamps every aligned row with its uncertainty. The uncertainty bound is
one named setting (default 5 ms); an aligned read over the bound is a
refusal, and the raw series is never rewritten by alignment.
