# Seam: training and export as the design engine uses them

Provider: data-science-mcp CONN-DATA-SCIENCE-MCP-NETWORK-TRAINING-R001
Consumer: medulla MEDULLA-NETWORK-DESIGN-R004.2

## Wire shape

The engine sends the canonical description, the budget and the data set reference. The connector returns the trained export reference and its digest. It also returns the held-out accuracy as a measured value with the data set digest.

## Refusal codes

`BUDGET_EXCEEDED` leaves the record in its state with the code. `ACCURACY_BELOW_REQUIREMENT` is raised by the engine, not by the connector (R004.2).

## Authoritative types

The request and result fields are authoritative in data-science-mcp (`contracts/network-training.md`, planned there).

## Test vectors

`crates/medulla-network/tests/vectors/network_training_*.json` (planned) hold a passing result and a result below the accuracy bound.
