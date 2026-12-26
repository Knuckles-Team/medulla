# Seam: durable run units for checkpoint resume

Provider: medulla MEDULLA-ORCH-VOCAB-R009.700
Consumer: meristem MERISTEM-RUN-R001.8

## Wire shape

The host checkpoint port of a Meristem run writes one node per durable unit. It writes through the engine client `add_node`. The node carries `node_type` `DurableUnit`, `unit_id`, `run_id`, `status`, `artifact_refs` and an optional `resumed_from`. The node id equals `unit_id`. `status` is closed: `in_flight`, `completed`, `failed` or `abandoned`. A unit links to its `:RunTrace` by `run_id`. An equal re-send is a replay and changes nothing. A list read by status uses `Method::Uql`. A resumed run reads its prior units in `unit_id` order. Meristem does not write these nodes yet; that writer is specified, not built.

## Refusal codes

`DURABLE_UNIT_RUN_MISSING` refuses a unit without a `run_id`, and nothing is stored. `DURABLE_UNIT_RUN_CONFLICT` refuses a unit id reused with a different run. A unit that does not decode, or whose node id is not its `unit_id`, refuses as malformed. A unit for a run in another tenant reads as absent.

## Authoritative types

`DurableUnit`, `DurableUnitStatus` and `units_in_resume_order` in `crates/medulla-types/src/durable_unit.rs`. `validate_durable_unit` in `crates/medulla-handler-graph-operations/src/harness_admission.rs`. On the Meristem side, `RunCheckpointPort` in `meristem/host_ports.py` is the host port.

## Test vectors

`crates/medulla-types/src/durable_unit.rs::tests::status_is_closed_and_round_trips` holds the JSON round trip. `tests/orchestration/test_durable_units_served.py` holds the served replay, conflict and missing-run cases. A Meristem resume test against these shapes is specified, not built.
