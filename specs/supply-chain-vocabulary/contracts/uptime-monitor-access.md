# Seam: uptime monitor access contract

Provider: uptime-kuma-agent CONN-UPTIME-KUMA-AGENT-CONNECTOR-CONTENT-R005
Consumer: medulla MEDULLA-SUPPLY-VOCAB-R006
Consumer: medulla MEDULLA-SUPPLY-VOCAB-R006.2
Consumer: medulla MEDULLA-SUPPLY-VOCAB-R006.4

## Wire shape

The connector declares one `ac:AccessContract` for the entity `monitor`. The contract names the class, the source, the key field `id` and the existing read tool. The recorded response carries the columns `hostname` and `status`. Medulla resolves each monitor to `infra:Service` in the fixture of R006.4. That fixture keys the service on the monitor field `url`, whose host is the `hostname` column. Decision D-10 of `research.md` records this field-name gap.

## Refusal codes

None. A monitor that matches no service leaves that service uncovered. The report then abstains with the typed `Uncovered` verdict.

## Authoritative types

The connector owns `uptime_kuma_agent/ontology/access_contracts.ttl`. Medulla owns `crates/medulla-core/tests/fixtures/vm_uptime.ttl` and the `infra:Service` class of the infrastructure module.

## Test vectors

The connector test `tests/test_access_contracts.py::test_competency_contracts_certified` validates the recorded response against the contract. The R006.4 test validates the medulla fixture against the virtual-graph shapes.
