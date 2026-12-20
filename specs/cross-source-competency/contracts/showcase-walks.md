# Showcase walks (MEDULLA-CQ-XSRC-R040 to R047)

Provider: medulla MEDULLA-CQ-XSRC-R040
Consumer: medulla MEDULLA-CQ-XSRC-R008.5

## Wire shape

Request `Method::CrossSourceQuestion { question }` with `question` one of the 15 served names (the seven base names of `MEDULLA-CQ-XSRC-R008` and `uc_q1`, `uc_q2`, `uc_q3`, `uc_q4`, `uc_q5`, `uc_q7`, `uc_q8`, `uc_q9`; `uc_q6` is the proof question of `MEDULLA-CQ-RESEARCH-R003` and is not a walk); the answer is `CrossSourceReport { question, items, sources_used, abstentions, joins }`.

## Refusal codes

`CQ_XSRC_UNKNOWN_QUESTION` for a name outside the 15 served names; `CQ_XSRC_ITEM_WITHOUT_SOURCE` for a visible answer node without a `source` property; both are declared in `crates/medulla-types-contract/src/contract/server_error_code.rs`.

## Authoritative types

`CrossSourceQuestionId` in `crates/medulla-source-types/src/cross_source_report.rs`; the walk tables in `crates/medulla-source-types/src/showcase_walk.rs` (new) and `crates/medulla-source-types/data/showcase_walks.json` (new).

## Test vectors

The expected rows per question are the hop tables below; the fixtures are built by `tests/federated/showcase_fixture.py::build(question, variant)` (new).

## Definition

Each walk answers one served question name of `Method::CrossSourceQuestion`. The authoritative data is `crates/medulla-source-types/data/showcase_walks.json` (new); this document is the human-readable form that the data file and its test are written from. Hop `k` joins class `k-1` to class `k` by the typed edge `reaches<ToClass>` (the `relationship` property of the edge blob). An INFERABLE hop has no stored edge: its source node has an edge `reaches<ToClass>Via1` to a node of type `<ToClass>Link`, and that node has an edge `reaches<ToClass>Via2` to the target node. A node id is `<question>:<Class>` (for example `uc_q1:Repository`) and a via node id is `<question>:hop<kk>:via`; every node carries the property `source` = `ucq<N>-source`.

Item model of the report: one item per hop with `subject_iri` = `urn:medulla:walk:<question>:hop:<kk>`, `related` = [(`from`, class), (`join_state`, state), (`property`, `reaches<ToClass>`), (`to`, class)] and, for a MISSING hop, (`unblocked_by`, the property); one `Disconnected { class: <ToClass> }` abstention per MISSING hop; when no hop is MISSING, also one item per check `urn:medulla:walk:<question>:check:<name>` with `related` [(`verdict`, `pass` or `deferred`)] and one per action `urn:medulla:walk:<question>:action:<name>` with `related` [(`approvers`, roles joined by `;`), (`gate`, `approval_required`)]. A native check reports `pass`; a deferred check (statistical decision or prover claim) reports `deferred`. No check or action item is served while any hop is MISSING.

## Public catalogue binding

Every walk is the sequence of steps of the public use-case case it is bound to (`use-cases/data/usecases.json` of the public catalogue, checked on 2026-12-18), and the table of each walk names that case. The addresses `uc_q4`, `uc_q5` and `uc_q9` are three old addresses of one case, so the three names serve one hop table. The old walks that followed a longer organisation scenario are retired.

| Name | Public case |
|---|---|
| `uc_q1` | `secrets-behind-a-repository` |
| `uc_q2` | `incident-to-projects` |
| `uc_q3` | `small-business-month-end` |
| `uc_q4`, `uc_q5`, `uc_q9` | `virtual-graph-across-systems` |
| `uc_q7` | `plan-the-week-of-meals` |
| `uc_q8` | `hand-a-task-to-agents` |

## uc_q1 (R040): deploy token exposure

Public case: `secrets-behind-a-repository`; the walk is the case's steps, in order, and nothing else. Hops 3; INFERABLE hops [2]; MISSING hops in the `gap` fixture [3]. Fixture `gap`: 5 nodes, 3 edges; fixture `full`: 5 nodes, 4 edges. Root classes for the authority seed: Repository, Alert.

| Hop | From | Property | To | State in `gap` |
|---|---|---|---|---|
| 01 | Repository | `reachesWorkflowRun` | WorkflowRun | EXISTS |
| 02 | WorkflowRun | `reachesSecret` | Secret | INFERABLE |
| 03 | Secret | `reachesAlert` | Alert | MISSING |

Checks: `shacl_secret_has_owner` (native).
Actions: `delete_exposed_secret` (approvers: security_lead).

## uc_q2 (R041): incident to code projects

Public case: `incident-to-projects`; the walk is the case's steps, in order, and nothing else. Hops 3; INFERABLE hops [2]; MISSING hops in the `gap` fixture [3]. Fixture `gap`: 5 nodes, 3 edges; fixture `full`: 5 nodes, 4 edges. Root classes for the authority seed: Incident, Pipeline.

| Hop | From | Property | To | State in `gap` |
|---|---|---|---|---|
| 01 | Incident | `reachesApplication` | Application | EXISTS |
| 02 | Application | `reachesCodeProject` | CodeProject | INFERABLE |
| 03 | CodeProject | `reachesPipeline` | Pipeline | MISSING |

Checks: `shacl_incident_names_one_application` (native).
Actions: none.

## uc_q3 (R042): month-end books

Public case: `small-business-month-end`; the walk is the case's steps, in order, and nothing else. Hops 4; INFERABLE hops [2]; MISSING hops in the `gap` fixture [4]. Fixture `gap`: 6 nodes, 4 edges; fixture `full`: 6 nodes, 5 edges. Root classes for the authority seed: Business, PaymentEntry.

| Hop | From | Property | To | State in `gap` |
|---|---|---|---|---|
| 01 | Business | `reachesSalesInvoice` | SalesInvoice | EXISTS |
| 02 | SalesInvoice | `reachesStockBin` | StockBin | INFERABLE |
| 03 | StockBin | `reachesPurchaseInvoice` | PurchaseInvoice | EXISTS |
| 04 | PurchaseInvoice | `reachesPaymentEntry` | PaymentEntry | MISSING |

Checks: `shacl_payment_within_cash` (native).
Actions: `create_draft_payment_entry` (approvers: bookkeeper), `submit_payment_entry` (approvers: business_owner).

## uc_q4 (R043): ask across systems in place

Public case: `virtual-graph-across-systems`; the walk is the case's steps, in order, and nothing else. Hops 3; INFERABLE hops none; MISSING hops in the `gap` fixture [2]. Fixture `gap`: 4 nodes, 2 edges; fixture `full`: 4 nodes, 3 edges. Root classes for the authority seed: Question, Answer.

| Hop | From | Property | To | State in `gap` |
|---|---|---|---|---|
| 01 | Question | `reachesSourceChoice` | SourceChoice | EXISTS |
| 02 | SourceChoice | `reachesSourceRead` | SourceRead | MISSING |
| 03 | SourceRead | `reachesAnswer` | Answer | EXISTS |

Checks: `shacl_answer_names_sources` (native).
Actions: none.

## uc_q5 (R044): ask across systems in place (second address)

This address answers the same case as `uc_q4` and serves the same hop table under its own name.
Public case: `virtual-graph-across-systems`; the walk is the case's steps, in order, and nothing else. Hops 3; INFERABLE hops none; MISSING hops in the `gap` fixture [2]. Fixture `gap`: 4 nodes, 2 edges; fixture `full`: 4 nodes, 3 edges. Root classes for the authority seed: Question, Answer.

| Hop | From | Property | To | State in `gap` |
|---|---|---|---|---|
| 01 | Question | `reachesSourceChoice` | SourceChoice | EXISTS |
| 02 | SourceChoice | `reachesSourceRead` | SourceRead | MISSING |
| 03 | SourceRead | `reachesAnswer` | Answer | EXISTS |

Checks: `shacl_answer_names_sources` (native).
Actions: none.

## uc_q7 (R045): week of meals

Public case: `plan-the-week-of-meals`; the walk is the case's steps, in order, and nothing else. Hops 3; INFERABLE hops none; MISSING hops in the `gap` fixture [3]. Fixture `gap`: 4 nodes, 2 edges; fixture `full`: 4 nodes, 3 edges. Root classes for the authority seed: Recipe, Ingredient.

| Hop | From | Property | To | State in `gap` |
|---|---|---|---|---|
| 01 | Recipe | `reachesMenu` | Menu | EXISTS |
| 02 | Menu | `reachesShoppingList` | ShoppingList | EXISTS |
| 03 | ShoppingList | `reachesIngredient` | Ingredient | MISSING |

Checks: `shacl_menu_has_seven_dinners` (native).
Actions: `add_dinners_to_plan` (approvers: household_planner), `add_ingredients_to_list` (approvers: household_planner).

## uc_q8 (R046): review and merge pull requests

Public case: `hand-a-task-to-agents`; the walk is the case's steps, in order, and nothing else. Hops 3; INFERABLE hops [3]; MISSING hops in the `gap` fixture [2]. Fixture `gap`: 5 nodes, 3 edges; fixture `full`: 5 nodes, 4 edges. Root classes for the authority seed: Repository, MergeDecision.

| Hop | From | Property | To | State in `gap` |
|---|---|---|---|---|
| 01 | Repository | `reachesPullRequest` | PullRequest | EXISTS |
| 02 | PullRequest | `reachesCheckRun` | CheckRun | MISSING |
| 03 | CheckRun | `reachesMergeDecision` | MergeDecision | INFERABLE |

Checks: `shacl_checks_green_before_merge` (native).
Actions: `merge_pull_request` (approvers: repository_owner).

## uc_q9 (R047): ask across systems in place (third address)

This address answers the same case as `uc_q4` and serves the same hop table under its own name.
Public case: `virtual-graph-across-systems`; the walk is the case's steps, in order, and nothing else. Hops 3; INFERABLE hops none; MISSING hops in the `gap` fixture [2]. Fixture `gap`: 4 nodes, 2 edges; fixture `full`: 4 nodes, 3 edges. Root classes for the authority seed: Question, Answer.

| Hop | From | Property | To | State in `gap` |
|---|---|---|---|---|
| 01 | Question | `reachesSourceChoice` | SourceChoice | EXISTS |
| 02 | SourceChoice | `reachesSourceRead` | SourceRead | MISSING |
| 03 | SourceRead | `reachesAnswer` | Answer | EXISTS |

Checks: `shacl_answer_names_sources` (native).
Actions: none.

