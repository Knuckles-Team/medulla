# MEDULLA-MODEL-SERVING — Quickstart

Governing spec: [spec.md](spec.md). This lane files the spec; the commands
below are the proofs the implementation lanes run.

## Scenario: register, verify and run a model

1. Register an artifact, verify it and activate it:
   `pytest tests/test_model_artifact.py -v`.
2. Run a fixture graph on the CPU, with the wide kernels masked off:
   `pytest tests/test_model_inference_cpu.py -v`.
3. Run through the admission queue and the cache:
   `pytest tests/test_model_admission.py -v`.
4. Call the engine method and read the run record:
   `pytest tests/test_model_infer_method.py tests/test_model_run_record.py -v`.

## Scenario: place a large model

`pytest tests/test_model_inference_accel.py tests/test_model_endpoint_provider.py -v`
proves the fallback, the digest pin and the deadline refusal against a
fixture device and a fixture endpoint.
