# Join questions (MEDULLA-CQ-XSRC-R029.1 to R029.3 and R030)

Provider: medulla MEDULLA-CQ-XSRC-R029.1
Consumer: medulla MEDULLA-CQ-XSRC-R008.5

## Wire shape

Request `Method::CrossSourceQuestion { question }` with `question` one of `incident_projects`, `shopping_list_items`, `incident_symbols`, `meals_nutrition_targets`; the answer is `CrossSourceReport` with `items` and `joins`.

## Refusal codes

`CQ_XSRC_UNKNOWN_QUESTION` for a name outside the 15 served names; `CQ_XSRC_ITEM_WITHOUT_SOURCE` for a visible answer node without a `source` property; both are declared in `crates/medulla-types-contract/src/contract/server_error_code.rs`.

## Authoritative types

`JoinQuestion` in `crates/medulla-source-types/src/join_question.rs` (new); `JoinStatus` in `crates/medulla-source-types-machine/src/join_grounding.rs` (new).

## Test vectors

Each question's fixture and expected rows are in the cards of MEDULLA-CQ-XSRC-R029.1, R029.2, R029.3 and R030; fixtures are built by `tests/federated/join_fixture.py::build(question)` (new).

## Definition

Four served question names of `Method::CrossSourceQuestion`. Each is one static entry of `crates/medulla-source-types/src/join_question.rs` (new). The answer carries `items`, and the field `joins` of MEDULLA-CQ-XSRC-R004.6.

| Question | Start label | Join | End label | Grounding property IRI |
|---|---|---|---|---|
| `incident_projects` | `Incident` | edge `affectsEntity` to `Service`, then the approved `owl:sameAs` edge (`approved_by` non-blank) | `SoftwareProject` | `http://www.w3.org/2002/07/owl#sameAs` |
| `shopping_list_items` | `ShoppingListItem` | edge `listsItem` to a key node `linkkey:shopping-item-link:*`, then the edge `hasLinkKey` from the end node to the same key node | `Food` | `https://knuckles-team.github.io/ontology/core#listsItem` |
| `incident_symbols` | `Incident` | edge `affects` with `approved_by` non-blank | `SYMBOL` | `https://knuckles-team.github.io/ontology/core#affects` |
| `meals_nutrition_targets` | `NutritionTarget` | edge `hasLinkKey` to a key node `linkkey:meal-nutrition-link:*`, then the edge `hasLinkKey` from the end node to the same key node | `Recipe` | `https://knuckles-team.github.io/ontology/core#hasLinkKey` |

Edge reference of a `Grounded` join: `<left id>-><right id>` for a direct edge, `<left id>-><key node id>` for a key node join. Joins sort by (`left`, `right`); items sort by `subject_iri`.

Fixtures are built by `tests/federated/join_fixture.py::build(question)` (new); node and edge counts are in each row card: 6 nodes and 3 edges, 7 nodes and 4 edges, 3 nodes and 2 edges, 6 nodes and 4 edges, in the order of the table.
