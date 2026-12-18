# MEDULLA-SDLC — Data model

Governing plan: [plan.md](plan.md). This file lists the records that the delivery rows (R019) add. Each ontology class extends an engine core class.

## Ontology classes

| Class | Parent | Meaning |
|---|---|---|
| `:Delivery` | `:Ticket` | One slice on its way to a merged pull request |
| `:DeliveryAssignment` | `bfo:0000015` | One run bound to a delivery |
| `:DeliveryReport` | `bfo:0000031` | The state an assignment reports |
| `:DeliveryMandate` | `bfo:0000031` | The immutable scope and basis of a delivery |
| `:FeedbackEvent` | `bfo:0000015` | One check, review, comment or merge event of the code host |
| `:Review` | `bfo:0000015` | One review of a proposal by a person or an automated reviewer |
| `:ReviewThread` | `bfo:0000031` | One review thread on a proposal |
| `:MergeArming` | `bfo:0000015` | One arming verdict for a proposal head |

## Relations

| Property | Domain | Range |
|---|---|---|
| `:deliversRequirement` | `:Delivery` | `sdd:Requirement` |
| `:opensProposal`, `:followsProposal` | `:Delivery` | `:CodeChangeProposal` |
| `:assignmentOf` | `:DeliveryAssignment` | `:Delivery` |
| `:assignedRun` | `:DeliveryAssignment` | `:RunTrace` |
| `:reportOf` | `:DeliveryReport` | `:DeliveryAssignment` |
| `:mandateOf` | `:DeliveryMandate` | `:Delivery` |
| `:feedbackFor` | `:FeedbackEvent` | `:Delivery` |
| `:feedbackOn` | `:FeedbackEvent` | `:CodeChangeProposal` |
| `:reviewOf` | `:Review` | `:CodeChangeProposal` |
| `:threadOf` | `:ReviewThread` | `:CodeChangeProposal` |
| `:checkRunOf` | `:CheckRun` | `:CodeChangeProposal` |
| `:armingOf` | `:MergeArming` | `:CodeChangeProposal` |
| `:armedAtHead` | `:MergeArming` | `xsd:string` |

## Rust records

- `Delivery{id, tenant, repo, slice_root, scope_rows, mandate, proposals: Vec<DeliveryProposal>, follows, assignments, inputs: Vec<DeliveryInput>, attention: Option<DeliveryQuestion>, ended, seq, created_at}`.
- `DeliveryMandate{strength, basis, policy_version, actor, scope_rows, project_mode}`; `project_mode` is the `ProjectMode` enum.
- `DeliveryAssignment{id, run_trace_id, state, report: Option<AssignmentReport>, started_at, ended_at, ended_reason}`.
- `AssignmentReport{state, summary, proposal, evidence, seq}`, `DeliveryInput{event_id, kind, source, seq}`, `DeliveryQuestion{text, raised_by, seq}` and `DeliveryProposal{id, state}` (R019.7).
- `seq` is the per-delivery sequence from `Delivery::next_seq`. It orders reports against inputs; wall-clock time never does.
- Closed sets: `DeliveryReportState`, `DeliveryOutcome`, `FeedbackKind`, `ArmingVerdict`, `InputSource`, `ProposalState`, `ProposalEvent` and `DeliveryStage`.
- `ProposalState` runs the edge table `DELIVERY_PROPOSAL_MACHINE`: `open` → `merged` or `closed`, and `closed` → `open`.

The derived stage is not a record. `derive_stage` computes it on each read (R019.7).

## State machine types

- Rows `MEDULLA-SDLC-R030`: each machine type stores one state field and exposes one `apply` (or `step`) function that returns `TransitionRefused` for an illegal transition.
- Deleted fields: the dual-truth flags and literals named in the rows (for example `terminal`, `tombstone`, `reclaimed`, `cancel_requested`, `active`, `revoked`, `destination_installed`).

### State machine fields

- `DefectMachine`. States: `New`, `Triaged`, `Fixing`, `Fixed`, `Verified`, `Closed`, `Rejected`. Persisted state: `status` (enum `DefectStatus`, `crates/medulla-source-types/src/lifecycle.rs:256`).

## Row-level spec vocabulary (R014.10)

A spec row is a `:Requirement`. Its computed state is a `:RowStatus` (`:SpecifiedStatus`, `:LandedStatus`, `:VerifiedStatus`). A row links to rows it needs by `dependsOnRow`. It links to the provider and consumer `:SeamSide` of each seam. It links to its `:BoundTest` by `boundTest`, and by `verifiedBy` when the test file exists. It links to each `:Commit` by `implementedByCommit`. A `:Commit` carries one `commitHash`. A row links to its `:RefusalCode`, `:ShapeStatement` and `:GlossaryTerm` records. Every new class extends a class that rolls up to the core.

## Release builders (R018.5 to R018.8)

| Class | Parent | Meaning |
|---|---|---|
| `:Builder` | `bfo:0000040` | One machine class that builds artifacts for named targets |
| `:BuildJob` | `bfo:0000015` | One build job record of R018.4, with its builder, target and members |
| `:ArtifactMember` | `bfo:0000031` | One named artifact of a build job, with its sha256 digest and size |

| Property | Domain | Range |
|---|---|---|
| `:buildsTarget` | `:Builder` | `xsd:string` |
| `:hostClass` | `:Builder` | `xsd:string` (`owned` or `hosted`) |
| `:builtBy` | `:BuildJob` | `:Builder` |
| `:memberOf` | `:ArtifactMember` | `:BuildJob` |
| `:requiredTarget`, `:optionalTarget` | `:Release` | `xsd:string` |

Rust records: `Builder{id, targets, capabilities, host_class, concurrency, toolchain_digest, state}`, `BuildJobFields{builder, target, source_tree, toolchain_digest, log_digest, members: Vec<ArtifactMember>}` and `ArtifactMember{name, sha256, size}`. The artifact set of a Release is derived on each read and is not stored.

## State machine: builder

Owner: `BuilderMachine::apply` in `crates/medulla-source-types/src/builder_machine.rs` (MEDULLA-SDLC-R018.5). Stored field: the builder node's `state`.

| From | Event | To |
|---|---|---|
| Registered | Activated | Active |
| Active | DrainRequested | Draining |
| Draining | Resumed | Active |
| Draining | Retired | Retired |
| Registered | Retired | Retired |

Initial: Registered (set when the builder record is first written)
Terminal: Retired
Refusal: TRANSITION_REFUSED
Illegal pairs: Registered+DrainRequested, Registered+Resumed, Active+Activated, Active+Retired, Draining+Activated, Retired+Activated, Retired+Resumed
