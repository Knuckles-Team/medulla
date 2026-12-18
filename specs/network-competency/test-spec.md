# MEDULLA-CQ-NETWORK — Test specification

Governing spec: [spec.md](spec.md).

Test contract for the rows of `MEDULLA-CQ-NETWORK`. Each test names its row and the scenario it proves.

## Positive and negative

- **T-001** (`MEDULLA-CQ-NETWORK-R001.1`): A served test answers the question for a Ranked record, a Final record and a Refused record. (`tests/network/test_network_cq_served.py::test_which_network_fits_returns_the_chosen_digest_and_limits`) (planned).
- **T-002** (`MEDULLA-CQ-NETWORK-R001.2`): A served test checks that the count of dropped candidates equals the count of candidates with a reason. (`tests/network/test_network_cq_served.py::test_why_lists_a_reason_for_every_dropped_candidate`) (planned).
- **T-003** (`MEDULLA-CQ-NETWORK-R001.3`): A served test checks the phrase, the receipt and the checker level of each claim. That a latency claim reads measured. (`tests/network/test_network_cq_served.py::test_proved_lists_basis_receipt_and_checker_level_per_claim`) (planned).

## Failure modes

| Row | Invalid input. | Missing dependency. | Concurrency or race. | Partial failure. | Retry and idempotency. | Timeout or limit. | Authz boundary. | Upgrade, migration, rollback. |
|---|---|---|---|---|---|---|---|---|
| `MEDULLA-CQ-NETWORK-R001.1` | MEDULLA-CQ-NETWORK-R001.1. | MEDULLA-CQ-NETWORK-R001.1. | n/a: the question reads a snapshot. | n/a: the row returns a value or refuses. | n/a: a repeat with the same input gives the same result. | n/a: the work is bounded by the knobs and budgets of the row. | n/a: the row checks no principal. The served operation of its entry point checks scope. | n/a: no stored format changes. |
| `MEDULLA-CQ-NETWORK-R001.2` | MEDULLA-CQ-NETWORK-R001.2. | MEDULLA-CQ-NETWORK-R001.2. | n/a: the question reads a snapshot. | n/a: the row returns a value or refuses. | n/a: a repeat with the same input gives the same result. | n/a: the work is bounded by the knobs and budgets of the row. | n/a: the row checks no principal. The served operation of its entry point checks scope. | n/a: no stored format changes. |
| `MEDULLA-CQ-NETWORK-R001.3` | MEDULLA-CQ-NETWORK-R001.3. | MEDULLA-CQ-NETWORK-R001.3. | n/a: the question reads a snapshot. | n/a: the row returns a value or refuses. | n/a: a repeat with the same input gives the same result. | n/a: the work is bounded by the knobs and budgets of the row. | n/a: the row checks no principal. The served operation of its entry point checks scope. | n/a: no stored format changes. |
