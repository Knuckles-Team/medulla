# Seam: work halt

Provider: medulla MEDULLA-DURABLE-KERNEL-R956.1
Provider: medulla MEDULLA-DURABLE-KERNEL-R956.3
Provider: medulla MEDULLA-DURABLE-KERNEL-R956.5
Provider: medulla MEDULLA-DURABLE-KERNEL-R956.6
Consumer: arbora ARBORA-OPS-R022.2.24
Consumer: arbora ARBORA-OPS-R022.2.25
Consumer: arbora ARBORA-OPS-R022.2.26
Consumer: arbora ARBORA-OPS-R022.2.30
Consumer: arbora ARBORA-OPS-R022.2.31
Consumer: arbora ARBORA-OPS-R022.2.32

## Wire shape

- `WorkHaltRaise { scope, reason }` -> `{ record }`. `scope` is `{ kind: "person", person }` or `{ kind: "tenant" }`; the tenant comes from the verified identity.
- `WorkHaltGet { scope }` -> `{ record }`. `record` is `{ scope, state, revision, raised_by, raised_via, raised_at_ms, reason }`.
- `WorkHaltHeld { scope, limit, cursor }` -> `{ entries: [{ kind, id, agent, person, since_ms, effect_open }], next_cursor }`. `kind` is `running`, `queued`, `schedule` or `trigger`.
- `WorkHaltLift { scope, revision, restart: [{ kind, id }] }` -> `{ record }`.
- The outbox topic `work.halt` carries `{ scope, state, revision, changed_by, via, at_ms }`.
- `state` is `free`, `raising`, `held` or `lifting`. Work may start in `free` only.

## Refusal codes

`WORK_HALTED` (work may not start), `WORK_HALT_UNKNOWN` (a shard has not compared its copy; try again), `WORK_HALT_PERSON_REQUIRED` (only a person lifts), `REVISION_CONFLICT`, `TRANSITION_REFUSED` and `ACCESS_DENIED`.

## Authoritative types

`WorkHaltRecord`, `WorkHaltState` and `HeldEntry` in `crates/medulla-jobs/src/work_halt.rs` (planned).

## Test vectors

The served test of `MEDULLA-DURABLE-KERNEL-R956.7` is the vector. The consumers prove their side against the same request and response types.
