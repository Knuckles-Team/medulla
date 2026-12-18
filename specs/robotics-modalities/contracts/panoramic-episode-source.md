# Contract — Panoramic multi-sensor episode source

Provider: medulla MEDULLA-ROBOTICS-MODALITIES-R018
Consumer: medulla MEDULLA-ROBOTICS-MODALITIES-R018

The gateway process runs the source-adapter lifecycle of the connector
SDK and batches the streams of one robot: a panoramic camera (with its
projection and orientation), depth, inertial, joint and action channels,
and per-sensor clock samples. The engine side owns the episode record, the
aligned read and the stores the channels land in; the gateway owns capture,
batching and checkpointing.

## Wire shape

A batch is a `Records` submission on the served `SourceIngest` surface
(the MEDULLA-UNIFIED-DATA-PLANE-R711 batch shape). Each record carries its
channel name, source time, payload reference and, for a camera record, the
projection declaration (kind, size, wrap flag, orientation quaternion).
Channel declarations (kind, rate, shape, unit, sensor clock, drop policy)
travel once per recording in the batch header. Clock samples are records of
their own channel.

## Refusal codes

Gateway side (provider): `SOURCE_PROJECTION_UNDECLARED`,
`SOURCE_CHANNEL_UNDECLARED`. Engine side (consumer):
`PANO_PROJECTION_UNSUPPORTED`, `PANO_ASPECT_INVALID`,
`EPISODE_CHANNEL_UNDECLARED`, `STREAM_CHANNEL_POLICY_UNDECLARED`.

## Authoritative types

The batch digest and the device identity follow the edge device ingest
contract ([edge-device-ingest.md](edge-device-ingest.md)); this contract adds
the projection declaration and the channel declarations, and no second
digest.

## Test vectors

Planned: `tests/test_robotics_episode.py::test_an_episode_reads_on_a_step_grid_with_validity`
(consumer side, bound to MEDULLA-ROBOTICS-MODALITIES-R018); the gateway side
keeps its own bound tests. A shared fixture records one panoramic frame
with its projection, one inertial record and one action record.
