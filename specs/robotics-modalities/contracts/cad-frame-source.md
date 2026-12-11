# Contract — CAD frame source feeding the frame tree

Provider: blender-connector CONN-BLENDER-CONNECTOR-R002
Provider: craft-suite-api CONN-CRAFT-SUITE-API-R004
Consumer: medulla MEDULLA-ROBOTICS-MODALITIES-R006

A robot's geometry starts in a design tool: the assembly's frames (the
base, each joint, the tool center point) are anchored in the CAD scene.
When a design-tool connector serves its scene surface, the frame anchors
are available as data: a frame name, its parent frame, a rigid
transform, and the scene revision they were read at. Medulla owns the
time dimension: the anchors enter the frame tree as stamped transforms
and are queryable as "pose of A in B at t" like any other frame; the CAD
side owns no time and never answers a pose query.

## Wire shape

The design-tool side serves, over its existing served surface (the
blender connector's proxied surface; the craft-suite content contract),
one record per frame anchor: `frame` (the scene-local name), `parent`
(the scene-local name of the parent frame, empty for the scene root),
`transform` (translation plus unit quaternion, right-handed), and
`revision` (the scene revision the anchors were read at). Medulla
ingests each anchor as a stamped transform sample in the frame tree
(R006): the scene root maps to the world frame, every other anchor to a
`CoordinateFrame` node, and the revision is recorded with the samples.
Re-ingesting the same revision is idempotent: identical anchors
overwrite nothing and add no duplicate sample.

## Refusal codes

Medulla side (consumer): `FRAME_PATH_MISSING` (an anchor names a parent
the tree has never seen), `FRAME_TRANSFORM_STALE` (a pose query needs a
sample older than the staleness bound), `FRAME_POSE_AMBIGUOUS` (two
stamped paths disagree). Design-tool side (providers): a scene whose
anchors cannot be read answers through the connector's own typed
refusals (the served surface's degradation and drift reports) and serves
no anchors; medulla refuses an anchor record that is not a mapping,
carries no parent name or no transform, and never invents one.

## Authoritative types

The transform is a rigid transform: translation (three floats, metres)
plus rotation (unit quaternion); the frame tree interpolates translation
linearly and rotation by slerp between stamped samples. Frame names are
opaque strings scoped to their scene revision; the tree keys a frame by
(scene revision, frame name), so two scenes never collide. The revision
is an opaque string the design tool serves; medulla compares it for
equality only.

## Test vectors

Planned (the implementation lane lands them with the rows):
`tests/test_robotics_frames.py::test_a_pose_chains_across_the_frame_graph`
and `tests/test_robotics_frames.py::test_a_missing_path_is_refused`
(consumer side, bound to MEDULLA-ROBOTICS-MODALITIES-R006). The shared
fixture is one small assembly scene — root, two joints, one tool anchor
— served as anchor records; the consumer test ingests it and asserts the
pose chain, and a second run asserts the re-ingest is idempotent. The
provider sides keep their own served-surface tests; this contract adds
no test to them.
