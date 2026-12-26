# Seam: fleet admission reservation transport

Provider: arbora ARBORA-CAPACITY-R750.755
Consumer: medulla MEDULLA-DECISION-ENGINE-R905

## Wire shape

The host carries the engine-native resource reservation (`ARBORA-CAPACITY-R750.755`) from the fleet forward to the engine: the admission request names the model endpoint, the endpoint's concurrent-agent limit and the reserved chat share. `MEDULLA-DECISION-ENGINE-R905` decides admit, queue or refuse; the host applies the decision at the door. The engine reads no usage ledger.

## Refusal codes

`CAPACITY_LIMIT_REACHED` when the limit is exhausted with no queue slot; `PARAMETER_INVALID` for a limit below one.

## Authoritative types

The decision parameters follow the `MEDULLA-DECISION-ENGINE-R825` capacity shape; the reservation record is the host's fleet scaling reservation type.

## Test vectors

`crates/medulla-handler-decide-family-tests/src/decide/stat_tests/agent_admission_tests.rs::the_reserved_chat_share_is_never_spent_by_background_admissions` proves the reserve; the host proves the reservation transport in its fleet scaling tests.
