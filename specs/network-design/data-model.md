# MEDULLA-NETWORK-DESIGN — Data model

The entities the rows add. The vocabulary uses the module `network` at the base `https://knuckles-team.github.io/ontology/network#`. Standard terms stay as published: `mls:Task`, `dcat:Dataset`, `prov:wasDerivedFrom`, `qudt:Unit`, `sosa:Observation`.

## Entities

| Entity | Parent | Fields |
|---|---|---|
| `NetworkTask` | `mls:Task` | kind (`classification` or `regression`), input kind (`tabular` or `sequence`), class count or target width |
| `DataSetDescriptor` | `dcat:Dataset` | content digest, sample count, feature count, sample length, label set size |
| `NetworkDescription` | core `Artifact` | descriptionDigest, input `TensorShape`, ordered `Layer` list, `NumberFormat` |
| `Layer` | core `Component` | operator, parameters, output `TensorShape` |
| `Requirement` | core `Constraint` | kind, bound, `qudt:Unit`, least accepted `Basis` |
| `Candidate` | `NetworkDescription` | rank, resolution id |
| `Elimination` | core `Observation` | candidate digest, requirement, limit kind, bound, value, basis, side |
| `DesignRecord` | core `Record` | task, data set digest, profile digest, used facts, requirements, candidates, eliminations, chosen digest, claims, approvals, measurements, supersedes, state |
| `Basis` | enumeration | proved, checked, tested, assumed, trusted, measured, estimated, declared |

The canonical form of a description is JSON with sorted keys and no whitespace; `descriptionDigest` is its SHA-256 in 64 lower-case hex characters. Weights are not part of the description. A trained export has its own digest (CONN-DATA-SCIENCE-MCP-NETWORK-TRAINING-R002).

## State machine: network-design

| From | Event | To |
|---|---|---|
| Requested | candidates_generated | Generated |
| Requested | no_candidate_fits | Refused |
| Generated | ranked | Ranked |
| Generated | all_eliminated | Refused |
| Ranked | proposal_recorded | Proposed |
| Proposed | approved | Approved |
| Proposed | rejected | Rejected |
| Approved | trained | Trained |
| Approved | accuracy_below | Generated |
| Trained | check_passed | Checked |
| Trained | check_failed | Generated |
| Trained | accuracy_below | Generated |
| Checked | deployed | Deployed |
| Deployed | measured_within | Deployed |
| Deployed | measured_outside | Generated |
| Deployed | finalised | Final |
| Proposed | profile_drift | Superseded |
| Approved | profile_drift | Superseded |
| Trained | profile_drift | Superseded |
| Checked | profile_drift | Superseded |
| Deployed | profile_drift | Superseded |
| Final | profile_drift | Superseded |

Initial: Requested.
Terminal: Refused, Rejected, Superseded.
Refusal: `NETWORK_TRANSITION_ILLEGAL`.
Illegal pairs: every state and event pair that the table does not list. Examples: `Generated` with `deployed`, `Checked` with `approved`, `Final` with `trained`, and any event on a terminal state.

Guards. `approved` needs a design approval receipt of ARBORA-OPS-R995 that the engine has read back. `deployed` needs a deploy approval receipt of ARBORA-OPS-R995 that binds the artifact digest and the machine. `check_passed` needs every due claim recorded and none unchecked. It also needs `export_matches` at the level `proved` or `checked` and a proof shape that conforms at the least level each requirement asks (MEDULLA-DECISION-ENGINE-R652.16). `finalised` needs the facts of MEDULLA-NETWORK-DESIGN-R002.3. `measured_outside` needs the rollback receipt of CONN-TUNNEL-MANAGER-DEVICE-DEPLOYMENT-R004 recorded first.
