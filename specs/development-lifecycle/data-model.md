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

## Workspace records (R040)

`Workspace` extends `bfo:0000031`. The kind `workspace` joins `LifecycleKind`. The closed fields are `schema_version`, `id`, `tenant`, `repo`, `branch`, `location_kind`, `location_machine`, `principal`, `trust`, `state`, `drafts`, `seq` and `updated_at`. The edges `checkoutOf`, `onBranch`, `atLocation`, `ownedBy`, `holdsDraft` and `acceptedFrom` join the closed edge set.

## State machine: workspace

Owner: `WorkspaceMachine::apply` in `crates/medulla-source-types/src/workspace_machine.rs` (MEDULLA-SDLC-R040.1). Stored field: the workspace node's `state`.

| From | Event | To |
|---|---|---|
| Provisioning | Provisioned | Ready |
| Provisioning | ProvisionFailed | Failed |
| Ready | IdleTimeout | Suspended |
| Suspended | Resumed | Ready |
| Suspended | ResumeFailed | Failed |
| Ready | HostLost | Failed |
| Failed | RetryRequested | Provisioning |
| Ready | CloseRequested | Stopped |
| Suspended | CloseRequested | Stopped |
| Failed | CloseRequested | Stopped |

Initial: Provisioning (set by the first fact of a workspace; the host state Absent is never stored)
Terminal: Stopped
Refusal: WORKSPACE_STATE_ILLEGAL
Illegal pairs: Provisioning+Resumed, Provisioning+IdleTimeout, Provisioning+HostLost, Provisioning+CloseRequested, Ready+Provisioned, Ready+Resumed, Suspended+IdleTimeout, Failed+Resumed, Stopped+any event

## State machine: workspace-trust

Owner: `WorkspaceTrustMachine::apply` in `crates/medulla-source-types/src/workspace_machine.rs` (MEDULLA-SDLC-R040.1). Stored field: the workspace node's `trust`.

| From | Event | To |
|---|---|---|
| Untrusted | TrustGranted | Trusted |
| Trusted | TrustRevoked | Untrusted |
| Trusted | HostChanged | Untrusted |

Initial: Untrusted
Terminal: none; trust moves both ways
Refusal: WORKSPACE_STATE_ILLEGAL
Illegal pairs: Untrusted+TrustRevoked, Untrusted+HostChanged, Trusted+TrustGranted
