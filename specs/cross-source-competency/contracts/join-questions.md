# Join questions (MEDULLA-CQ-XSRC-R029.1 to R029.3 and R030)

Four served question names of `Method::CrossSourceQuestion`. Each is one static entry of `crates/medulla-source-types/src/join_question.rs` (new). The answer carries `items`, and the field `joins` of MEDULLA-CQ-XSRC-R004.6.

| Question | Start label | Join | End label | Grounding property IRI |
|---|---|---|---|---|
| `incident_projects` | `Incident` | edge `affectsEntity` to `Service`, then the approved `owl:sameAs` edge (`approved_by` non-blank) | `SoftwareProject` | `http://www.w3.org/2002/07/owl#sameAs` |
| `shopping_list_items` | `ShoppingListItem` | edge `listsItem` to a key node `linkkey:shopping-item-link:*`, then the edge `hasLinkKey` from the end node to the same key node | `Food` | `https://knuckles-team.github.io/ontology/core#listsItem` |
| `incident_symbols` | `Incident` | edge `affects` with `approved_by` non-blank | `SYMBOL` | `https://knuckles-team.github.io/ontology/core#affects` |
| `meals_nutrition_targets` | `NutritionTarget` | edge `hasLinkKey` to a key node `linkkey:meal-nutrition-link:*`, then the edge `hasLinkKey` from the end node to the same key node | `Recipe` | `https://knuckles-team.github.io/ontology/core#hasLinkKey` |

Edge reference of a `Grounded` join: `<left id>-><right id>` for a direct edge, `<left id>-><key node id>` for a key node join. Joins sort by (`left`, `right`); items sort by `subject_iri`.

Fixtures are built by `tests/federated/join_fixture.py::build(question)` (new); node and edge counts are in each row card: 6 nodes and 3 edges, 7 nodes and 4 edges, 3 nodes and 2 edges, 6 nodes and 4 edges, in the order of the table.
