# Seam: workstream spend ceiling

Provider: medulla MEDULLA-DURABLE-KERNEL-R867.1
Provider: medulla MEDULLA-DURABLE-KERNEL-R867.1.3
Provider: medulla MEDULLA-DURABLE-KERNEL-R867.1.4
Consumer: arbora ARBORA-HOST-R031.2
Consumer: arbora ARBORA-OPS-R918.8
Consumer: meristem MERISTEM-HARNESS-CYCLE-R103.3

## Wire shape

Arbora reserves a token amount on the cell `spend:<workstream key>` through `AcquireCapacity` before a run is claimed, writes the lease id into the work item metadata, and the terminal commit settles the lease. A reservation that would pass the cap is denied with `CeilingExceeded`. `CapacityStatus` answers capacity, consumed, leased, remaining and a verdict of `within`, `warn` or `exceeded`. A human decision raises the cap through `UpdateCapacityCell`. The harness receives the run's token ceiling from the host and stops the run at that ceiling.

## Refusal codes

`SPEND_CAP_EXCEEDED`, `SPEND_CELL_UNSET` and `PRIORITY_NOT_ALLOWED_FOR_RESOURCE`.

## Authoritative types

`CapacityCell`, `CapacityLease` and `CapacityDenial` in `crates/medulla-mutation-types/src/capacity_lease.rs`.

## Test vectors

The served test named by `MEDULLA-DURABLE-KERNEL-R867.1.5` is the vector; the consumers prove their side against the same request and response types.
