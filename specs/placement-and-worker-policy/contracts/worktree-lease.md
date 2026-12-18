# Seam: exclusive checkout lease

Provider: medulla MEDULLA-PLACEMENT-R786.10
Consumer: medulla MEDULLA-PLACEMENT-R786.10

## Wire shape

Arbora takes one slot of the cell `worktree:<checkout key>` through `AcquireCapacity` before it admits a run that writes in a checkout. A second writer is denied with `Exhausted` naming the holders' work item ids. The holder releases with the fence the engine issued.

## Refusal codes

`Exhausted` with `holders`, `StaleFence`, `LeaseExpired` and `PRIORITY_NOT_ALLOWED_FOR_RESOURCE`.

## Authoritative types

`CapacityDenial` in `crates/medulla-mutation-types/src/capacity_lease.rs`.

## Test vectors

The served test named by `MEDULLA-PLACEMENT-R786.12` is the vector; the consumer proves its side against the same request and response types.
