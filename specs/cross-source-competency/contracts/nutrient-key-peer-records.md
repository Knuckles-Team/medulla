# Seam: shared nutrient key peer records

Provider: scion-sdk SCION-SOURCE-INGEST-R926.20
Provider: mealie-mcp CONN-MEALIE-MCP-CONNECTOR-CONTENT-R005
Provider: wger-agent CONN-WGER-AGENT-CONNECTOR-CONTENT-R005
Consumer: medulla MEDULLA-CQ-XSRC-R030

## Wire shape

Each connector publishes its records on the shared nutrient key: recipes and meals from the recipe venue (`CONN-MEALIE-MCP-CONNECTOR-CONTENT-R005`) and nutrition targets from the fitness venue (`CONN-WGER-AGENT-CONNECTOR-CONTENT-R005`) join as peers on the `meal-nutrition-link` key node `linkkey:meal-nutrition-link:nutrient:<name>`; the contract is the SDK's, not a second declaration. Medulla reads both sides through the admitted connectors and answers `MEDULLA-CQ-XSRC-R030` over the joined records; the question never writes to either venue.

## Refusal codes

A meal and a target that share no key node are reported not connected; a question outside the served set refuses `CQ_XSRC_UNKNOWN_QUESTION` (`MEDULLA-CQ-XSRC-R008.4`). An unreadable source is excluded and named.

## Authoritative types

The nutrient key vocabulary is the shared key the two connector rows publish; the join grounding is the shared `core:LinkKey` node of `MEDULLA-CQ-XSRC-R013`; `requiresNutrient` is not derived between peers (`MEDULLA-CQ-XSRC-R027`).

## Test vectors

`tests/federated/test_cross_source_questions_served.py::test_meals_against_nutrition_targets` proves the served question over the two connectors' recorded fixtures; each connector proves its own served surface in its connector-content test suite.
