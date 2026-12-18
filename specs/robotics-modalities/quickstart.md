# MEDULLA-ROBOTICS-MODALITIES — Quickstart

Governing spec: [spec.md](spec.md). This lane files the spec; the commands
below are the proofs the implementation lanes run.

## Scenario: land a scan, a recording and a device batch

1. Ingest one PLY scan and assert the typed point set and the blob digest:
   `pytest tests/test_robotics_pointcloud.py -v`.
2. Query it by bounding box and radius, and at level-of-detail:
   `pytest tests/test_robotics_pointcloud_index.py -v`.
3. Ingest one MCAP recording with image, IMU, odometry, point-cloud and
   transform topics, then replay a 30-second window twice and compare:
   `pytest tests/test_robotics_recording.py tests/test_robotics_replay.py -v`.
4. Ask the pose of the gripper camera in the base frame at a time inside
   the window, and again past the staleness bound:
   `pytest tests/test_robotics_frames.py -v`.
5. Send one device batch, resend it, and send a batch from an unknown
   device: `pytest tests/test_robotics_edge_ingest.py -v`.

## Scenario: constrain the vocabulary

`pytest tests/test_robotics_ontology.py tests/test_robotics_shapes.py -v`
passes, and the core-closed ontology gate stays green with the robotics
module loaded: `pytest tests/test_core_ontology_closed.py -v`.

## Scenario: the gateway build

`pytest tests/test_robotics_profile.py -v` proves the profile feature set
is closed and the boot refuses above the named memory bound.

## Scenario: a 360-degree episode with latents and predictions

1. Ingest an equirectangular and a cubemap panorama and resolve a tile:
   `pytest tests/test_robotics_panorama.py tests/test_robotics_sphere.py -v`.
2. Declare an episode over a recording window and read it on a step grid:
   `pytest tests/test_robotics_episode.py tests/test_robotics_trajectory_view.py -v`.
3. Write latents, search by tile and direction, and score a prediction:
   `pytest tests/test_robotics_latent.py tests/test_robotics_latent_index.py tests/test_robotics_prediction_error.py -v`.
4. Record a planning cycle and an action proposal, and prove the engine
   holds no execution path:
   `pytest tests/test_robotics_rollout.py tests/test_robotics_action_proposal.py -v`.
5. Freeze and export a training manifest:
   `pytest tests/test_robotics_manifest.py -v`.

## Full family run

`pytest tests/test_robotics_pointcloud.py tests/test_robotics_pointcloud_index.py tests/test_robotics_geo_joins.py tests/test_robotics_recording.py tests/test_robotics_replay.py tests/test_robotics_frames.py tests/test_robotics_ontology.py tests/test_robotics_shapes.py tests/test_robotics_clocks.py tests/test_robotics_edge_ingest.py tests/test_robotics_profile.py -v`
