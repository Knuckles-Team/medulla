# MEDULLA-ROBOTICS-MODALITIES tasks

Governing spec: [spec.md](spec.md). Design: [plan.md](plan.md). Rows: [requirements.md](requirements.md).

Producer first: the point-cloud modality (R001) lands before its index
(R002) and joins (R003); the frame tree (R006) lands before recordings
(R004) and the vocabulary (R007).

- [ ] T001 [US1] MEDULLA-ROBOTICS-MODALITIES-R001 Land the point-cloud reader and modality registration: PLY, PCD, LAS and LAZ parse to typed point sets with per-point attributes, the document lands as one content-addressed blob, and the four refusal codes fire.
- [ ] T002 [US1] MEDULLA-ROBOTICS-MODALITIES-R002 Land the voxel/octree index, the bounding-box and radius queries and the level-of-detail sets, with the index-build and query budgets measured.
- [ ] T003 [US1] MEDULLA-ROBOTICS-MODALITIES-R003 Land the geo and time joins: CRS prefilter through the geospatial R-tree, asof join through the time-series store, and the undeclared-CRS refusal.
- [ ] T004 [US1] MEDULLA-ROBOTICS-MODALITIES-R004 Land the recording reader: MCAP and ROS 2 bag topics dispatch to their owning stores, one recording record links them, and the unmapped-topic refusal fires; live topics ride the ROS 2 transport seam.
- [ ] T005 [US1] MEDULLA-ROBOTICS-MODALITIES-R005 Land replay by time window: per-topic cursors interleaved by source time, stable across repeats, invalid windows refused.
- [ ] T006 [US2] MEDULLA-ROBOTICS-MODALITIES-R006 Land the frame tree: stamped rigid transforms as graph edges, the pose walk with interpolation, and the stale, missing and ambiguous refusals.
- [ ] T007 [US2] MEDULLA-ROBOTICS-MODALITIES-R007 Land the robotics vocabulary module and shapes, register them in the catalog, and keep the core-closed ontology gate green.
- [ ] T008 [US2] MEDULLA-ROBOTICS-MODALITIES-R008 Land clock alignment: per-sensor offset and drift estimation, multi-rate alignment with per-row uncertainty, and the over-bound refusal.
- [ ] T009 [US1] MEDULLA-ROBOTICS-MODALITIES-R009 Land the store boundary of device batches: size and record bounds, device identity binding, digest-idempotent resend, queue backpressure — through the existing Records surface.
- [ ] T010 [US3] MEDULLA-ROBOTICS-MODALITIES-R010 Land the `robot-profile` feature set and the boot memory-bound check, and prove the feature set is closed.
- [ ] T011 [US1] MEDULLA-ROBOTICS-MODALITIES-R011 Add the `PredictedEmbeddingSequence` class and shape to the robotics module, the tensor blob write and the five refusals; prove the links read back and the refusals.
- [ ] T012 [US1] MEDULLA-ROBOTICS-MODALITIES-R012 Add the `PREDICTION_ERROR` function, the executor module and the unobserved rule; prove the reference error, the gap case and the provenance refusal.
- [ ] T013 [US1] MEDULLA-ROBOTICS-MODALITIES-R013 Count the sequence blob reference in the collector's referenced set and prove the offload and rehydrate round trip and the grace-period case.
- [ ] T014 [US1] MEDULLA-ROBOTICS-MODALITIES-R014 Add the `SensorEmbeddingBinding` class, shape and evidence check; prove the binding, the refusals and the idempotent repeat.
- [ ] T015 [US1] MEDULLA-ROBOTICS-MODALITIES-R015 Add the `evidence` field to the retrieval receipt and the binding lookup; prove the raw-frame fetch, the empty case and the filter.
- [ ] T016 [US1] MEDULLA-ROBOTICS-MODALITIES-R016 Add the inverse evidence lookup; prove the one-space and all-space cases and the unknown-address refusal.
