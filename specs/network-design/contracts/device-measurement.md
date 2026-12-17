# Seam: a measurement taken on the device

Provider: tunnel-manager CONN-TUNNEL-MANAGER-DEVICE-DEPLOYMENT-R003
Consumer: medulla MEDULLA-NETWORK-DESIGN-R002.3

## Wire shape

One `DeviceMeasurement` object: `metric` (`latency_ms_p50`, `latency_ms_p99`, `peak_memory_bytes`, `energy_mj_per_inference`), `value`, `unit`, `sample_count`, `method` (the harness name and version), `artifact_digest`, `device_profile_digest` and `taken_at`. The object is a `sosa:Observation` once ingested. A metric the device cannot measure (no power sensor) is absent and the response lists it under `not_measurable`.

## Refusal codes

`POWER_NOT_MEASURABLE`, `MEASUREMENT_HARNESS_FAILED`, `DEVICE_PROFILE_DRIFT` (the probe at measurement time differs from the profile of the record).

## Authoritative types

Owned by tunnel-manager (`tunnel_manager/device_deployment.py`, planned). The engine reads it as `sosa:Observation` of the `network` module.

## Test vectors

`tests/test_device_measure.py` in tunnel-manager (planned) and `tests/network/test_network_design_served.py::test_finality_without_a_measurement_lists_the_missing_item` in medulla share the JSON vectors `measurement_ok.json` and `measurement_no_power.json`.
