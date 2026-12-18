# MEDULLA-MODEL-SERVING tasks

Governing spec: [spec.md](spec.md). Design: [plan.md](plan.md). Rows: [requirements.md](requirements.md).

Producer first: the artifact record (R001) lands before the runtime (R002), the
accelerator class (R003) and the admission queue (R004) follow it, the run
record (R005) and the method (R006) wire it, and the remote provider (R007)
lands last.

- [ ] T001 [US1] MEDULLA-MODEL-SERVING-R001 Land the model artifact record, its signatures and the explicit lifecycle machine.
- [ ] T002 [US2] MEDULLA-MODEL-SERVING-R002 Land the CPU inference runtime: operator subset, element types, kernel selection without AVX2 and cost-based admission.
- [ ] T003 [US3] MEDULLA-MODEL-SERVING-R003 Land the accelerator execution class, the CPU fallback and the device-memory bound.
- [ ] T004 [US2] MEDULLA-MODEL-SERVING-R004 Land the latency-class admission queue, batching, residency and the output cache.
- [ ] T005 [US1] MEDULLA-MODEL-SERVING-R005 Land the inference run record and its link from stored latents.
- [ ] T006 [US2] MEDULLA-MODEL-SERVING-R006 Land `Method::Infer`, its permission, its capability entry and the unavailable answer.
- [ ] T007 [US3] MEDULLA-MODEL-SERVING-R007 Land the remote tensor endpoint provider behind the inference method with digest pinning.
