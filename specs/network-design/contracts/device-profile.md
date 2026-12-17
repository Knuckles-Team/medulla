# Seam: a device profile derived from a probe

Provider: tunnel-manager CONN-TUNNEL-MANAGER-DEVICE-DEPLOYMENT-R001
Consumer: medulla MEDULLA-MACHINE-R011.2

## Wire shape

The probe returns one object of the schema `device-profile-probe/v1`. The `inventory-probe-system/v1` fields plus `architecture`, `instruction_features` (list of lower-case names), `core_count`, `max_clock_hz`, `memory_total_bytes`, `power_sources` (list of `{kind, readable, unit}`) and `absent` (the facts the probe can not read). A fact the probe cannot read is absent from the object and listed under `absent`. No fact is defaulted. The probe never returns a credential.

## Refusal codes

`DEVICE_NOT_REACHABLE` (the host does not answer. The object has `reachable: false`), `DEVICE_NOT_PROBEABLE` (no shell transport for the device class). The engine maps an unreachable probe to no profile write and `PROFILE_PROBE_INVALID` for a malformed object.

## Authoritative types

The schema is owned by tunnel-manager (`tunnel_manager/system_intelligence.py`, `HARDWARE_PROBE_SCHEMA` and the new device-profile schema constant). The engine type is `ProbeSnapshot` of `machine-v1.ttl` and the profile of MEDULLA-MACHINE-R011.1.

## Test vectors

`tests/test_device_profile_probe.py` in tunnel-manager holds a probe object for a single-board computer with no instruction-feature file. One with a full feature list. The engine tests `crates/medulla-source-types-machine/src/machine/profile.rs::tests` load the same JSON vectors.
