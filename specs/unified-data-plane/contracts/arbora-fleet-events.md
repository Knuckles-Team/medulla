# Seam: fleet events from the alert receiver

Provider: medulla MEDULLA-UNIFIED-DATA-PLANE-R760.7
Consumer: medulla MEDULLA-UNIFIED-DATA-PLANE-R760.7

## Wire shape

Arbora receives alert webhooks at one authenticated route, maps each alert to one fleet event and sends it to the engine through `CreateNodeIfAbsent`. The node id holds tenant, source, fingerprint and `starts_at`. The engine keeps no raw payload. A re-fire has a new `starts_at`, so it is a new node. Arbora links an event to its incident through the alert case driver (`MEDULLA-UNIFIED-DATA-PLANE-R760.8`, `ARBORA-OPS-R069`): arbora decides no incident state, and the engine owns the link.

## Refusal codes

Medulla refuses with `FLEET_EVENT_FINGERPRINT_MISSING`, `FLEET_EVENT_STATUS_DOWNGRADE`, `FLEET_EVENT_TENANT_MISMATCH` and `FLEET_EVENT_FIELD_TOO_LARGE`, and with `INCIDENT_NOT_FOUND` for the link. A refusal writes no node.

## Authoritative types

The `FleetEvent` label of the observability pack and `IncidentAuthority` in `crates/medulla-server-router-arms/src/dispatch/incident.rs`.

## Test vectors

The served tests named by the provider rows are the vectors. Arbora proves its side against the same request and response types.
