# Seam: a measurement taken on the device

Provider: tunnel-manager CONN-TUNNEL-MANAGER-DEVICE-DEPLOYMENT-R003
Consumer: medulla MEDULLA-NETWORK-DESIGN-R002.3

## Wire shape

One `DeviceMeasurement` object per metric: `metric` (`latency_ms_p50`, `latency_ms_p99`, `peak_memory_bytes`, `energy_mj_per_inference`), `value`, `unit`, `sample_count`, `method` (harness name and version), `artifact_digest` (computed on the device), `device_profile_digest` and `taken_at`. A metric the device cannot measure is absent and listed under `not_measurable`. The harness comes from an allow-list.

## Refusal codes

`POWER_NOT_MEASURABLE`, `MEASUREMENT_HARNESS_FAILED` and `DEVICE_PROFILE_DRIFT`.

## Authoritative types

Owned here (`tunnel_manager/device_deployment.py`, planned).

## Test vectors

`tests/test_device_measure.py` (planned) holds the JSON vectors `measurement_ok.json` and `measurement_no_power.json`. The medulla tests share them.
