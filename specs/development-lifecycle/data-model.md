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

## State machine: release-stage

Owner: `ReleaseStage::apply` in new `crates/medulla-source-types/src/release_stage_machine.rs` (MEDULLA-SDLC-R018.12). Stored field: `stage` of the release node.

| From | Event | To |
|---|---|---|
| Scoped | BuildPassed | Candidate |
| Candidate | SmokePassed | Smoked |
| Smoked | SignOffApproved | SignedOff |
| SignedOff | PublishRecorded | Published |
| SignedOff | SignOffExpired | Smoked |
| Candidate | Reopen | Scoped |
| Smoked | Reopen | Scoped |
| SignedOff | Reopen | Scoped |
| Scoped | Abandon | Abandoned |
| Candidate | Abandon | Abandoned |
| Smoked | Abandon | Abandoned |
| SignedOff | Abandon | Abandoned |

Initial: Scoped (set when the release manifest is ingested)
Terminal: Published, Abandoned
Refusal: TRANSITION_REFUSED
Illegal pairs: the 30 pairs Scoped+SmokePassed, Scoped+SignOffApproved, Scoped+PublishRecorded, Scoped+SignOffExpired, Scoped+Reopen, Candidate+BuildPassed, Candidate+SignOffApproved, Candidate+PublishRecorded, Candidate+SignOffExpired, Smoked+BuildPassed, Smoked+SmokePassed, Smoked+PublishRecorded, Smoked+SignOffExpired, SignedOff+BuildPassed, SignedOff+SmokePassed, SignedOff+SignOffApproved, Published+BuildPassed, Published+SmokePassed, Published+SignOffApproved, Published+PublishRecorded, Published+SignOffExpired, Published+Reopen, Published+Abandon, Abandoned+BuildPassed, Abandoned+SmokePassed, Abandoned+SignOffApproved, Abandoned+PublishRecorded, Abandoned+SignOffExpired, Abandoned+Reopen, Abandoned+Abandon

`SignOffExpired` fires when a publish is recorded more than seven days after the approval.

A stage the manifest marks as not needed is passed by the engine in the same batch as the build record, with the stored fact `not_required`.

### Release planning answers

`ScopeRow`, `OrderRow`, `ReadinessRow` and `NotesRow` are answer rows of `SpecQuestion`. They are computed on each read and never stored. `Goal.priority` is the one stored input: 1 to 5, absent reads 3.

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
Illegal pairs: the 11 pairs Registered+DrainRequested, Registered+Resumed, Active+Activated, Active+Resumed, Active+Retired, Draining+Activated, Draining+DrainRequested, Retired+Activated, Retired+DrainRequested, Retired+Resumed, Retired+Retired

## Workspace records (R040)

`Workspace` extends `bfo:0000031`. The kind `workspace` joins `LifecycleKind`. The closed fields are `schema_version`, `id`, `tenant`, `repository`, `branch`, `location`, `location_machine`, `principal`, `trust`, `state`, `updated_at`, `rev` and `seq`. The field `rev` is the host revision that orders facts. The field `location` holds `local`, `remote`, `container` or `cloud`. The field `seq` counts the stored events. The drafts of a workspace are the targets of its `holdsDraft` edges, so no field repeats them. The edges `checkoutOf`, `onBranch`, `atLocation`, `ownedBy`, `holdsDraft` and `acceptedFrom` join the closed edge set.

The host reports a state snapshot, not an event. The engine derives the event from the pair of the stored state and the reported state: it is the one edge between them. The same state changes nothing. A pair with no edge refuses `WORKSPACE_STATE_ILLEGAL`. The first fact of a workspace creates the record in the reported state. The host sends each change as its own fact, in order, so no state is skipped.

## State machine: workspace

Owner: `WorkspaceMachine::apply` in `crates/medulla-source-types/src/workspace_machine.rs` (MEDULLA-SDLC-R040.1). Stored field: the workspace node's `state`. The event names are those of the host machine of the workspace host.

| From | Event | To |
|---|---|---|
| Provisioning | Provisioned | Ready |
| Provisioning | ProvisionFailed | Failed |
| Provisioning | Stop | Stopped |
| Ready | Suspend | Suspended |
| Suspended | Resume | Ready |
| Suspended | ResumeFailed | Failed |
| Ready | Fail | Failed |
| Failed | Retry | Provisioning |
| Ready | Stop | Stopped |
| Suspended | Stop | Stopped |
| Failed | Stop | Stopped |

Initial: the state of the first fact (the host state Absent is never stored)
Terminal: Stopped
Refusal: WORKSPACE_STATE_ILLEGAL
Illegal pairs: Provisioning+Suspend, Provisioning+Resume, Provisioning+ResumeFailed, Provisioning+Fail, Provisioning+Retry, Ready+Provisioned, Ready+ProvisionFailed, Ready+Resume, Ready+ResumeFailed, Ready+Retry, Suspended+Provisioned, Suspended+ProvisionFailed, Suspended+Suspend, Suspended+Fail, Suspended+Retry, Failed+Provisioned, Failed+ProvisionFailed, Failed+Suspend, Failed+Resume, Failed+ResumeFailed, Failed+Fail, Stopped+any event

## State machine: workspace-trust

Owner: `WorkspaceTrustMachine::apply` in `crates/medulla-source-types/src/workspace_machine.rs` (MEDULLA-SDLC-R040.1). Stored field: the workspace node's `trust`. The engine derives the event from the stored and reported trust. A host identity change reaches the engine as a `TrustRevoked` event.

| From | Event | To |
|---|---|---|
| Untrusted | TrustGranted | Trusted |
| Trusted | TrustRevoked | Untrusted |

Initial: the trust of the first fact
Terminal: none; trust moves both ways
Refusal: WORKSPACE_STATE_ILLEGAL
Illegal pairs: Untrusted+TrustRevoked, Trusted+TrustGranted
