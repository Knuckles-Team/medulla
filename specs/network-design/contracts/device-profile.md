# Seam: a device profile derived from a probe

Provider: tunnel-manager CONN-TUNNEL-MANAGER-DEVICE-DEPLOYMENT-R001
Consumer: medulla MEDULLA-MACHINE-R011.2

## Wire shape

The probe returns one object of the schema `device-profile-probe/v1`. It holds the `inventory-probe-system/v1` fields plus `architecture`, `instruction_features` (list of lower-case names), `core_count`, `max_clock_hz`, `memory_total_bytes`, `power_sources` (list of `{kind, readable, unit}`), `host_key_fingerprint`, `taken_at` and `absent` (the facts the probe cannot read). A fact the probe cannot read is absent from the object and listed under `absent`. No fact is defaulted. The probe never returns a credential.

## Refusal codes

`DEVICE_NOT_REACHABLE` (the host does not answer) and `DEVICE_NOT_PROBEABLE` (no shell transport for the device class). The consumer pins `host_key_fingerprint` and orders probes by `taken_at`.

## Authoritative types

The schema is owned here (`tunnel_manager/system_intelligence.py`, the device-profile schema constant, planned).

## Test vectors

`tests/test_device_profile_probe.py` (planned) holds a probe object for a single-board computer with no flag file and one with a full flag list. The medulla tests load the same JSON vectors.
