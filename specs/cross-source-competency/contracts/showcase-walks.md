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

Each walk answers one served question name of `Method::CrossSourceQuestion`. The authoritative data is `crates/medulla-source-types/data/showcase_walks.json` (new); this document is the human-readable form that the data file and its test are written from. Hop `k` joins class `k-1` to class `k` by the typed edge `reaches<ToClass>` (the `relationship` property of the edge blob). An INFERABLE hop has no stored edge: its source node has an edge `reaches<ToClass>Via1` to a node of type `<ToClass>Link`, and that node has an edge `reaches<ToClass>Via2` to the target node. A node id is `<question>:<Class>` (for example `uc_q1:PublicCommit`) and a via node id is `<question>:hop<kk>:via`; every node carries the property `source` = `ucq<N>-source`.

Item model of the report: one item per hop with `subject_iri` = `urn:medulla:walk:<question>:hop:<kk>`, `related` = [(`from`, class), (`join_state`, state), (`property`, `reaches<ToClass>`), (`to`, class)] and, for a MISSING hop, (`unblocked_by`, the property); one `Disconnected { class: <ToClass> }` abstention per MISSING hop; when no hop is MISSING, also one item per check `urn:medulla:walk:<question>:check:<name>` with `related` [(`verdict`, `pass` or `deferred`)] and one per action `urn:medulla:walk:<question>:action:<name>` with `related` [(`approvers`, roles joined by `;`), (`gate`, `approval_required`)]. A native check reports `pass`; a deferred check (statistical decision or prover claim) reports `deferred`. No check or action item is served while any hop is MISSING.

## Public catalogue binding

Checked on 2026-12-18 against the public use-case catalogue (`use-cases/data/usecases.json`, root-site commit `f144732`): its `aliases` field keeps each old `#uc-q<N>` address and names the case that answers it. Decision: the wire names and chains of this file stay as designed; this table states which public case each number is bound to and what the walk covers of it. A verdict `covers` means every system the case reads is a class on the chain; `partial` lists what is not.

| Name | Public case carrying the address | Verdict | What the chain does not walk |
|---|---|---|---|
| `uc_q1` | `secrets-behind-a-repository` (code host workflow runs, vault secrets, firing alerts) | partial | the workflow-run and firing-alert reads: the chain starts at the commit and ends at the closure record, and the alert read is the incident hop 19; the deploy-token and vault hops are the case's centre |
| `uc_q2` | `incident-to-projects` (incident, code projects, application configuration items, latest pipeline); served by the base name `incident_projects` | differs | the chain walks a merge request to commitments and not an incident to its code project; the public question is answered by `incident_projects` (MEDULLA-CQ-XSRC-R004 family), so `uc_q2` is kept as the engine's showcase of the same legacy number and reports its scenario in its own title |
| `uc_q3` | `small-business-month-end` (sales invoices, stock bins, supplier invoices) | partial | stock levels: the chain walks invoices, contracts and vendors, and no stock class |
| `uc_q4`, `uc_q5`, `uc_q9` | `virtual-graph-across-systems` (read each source in place, join, name the sources) | covers | none: each chain is a join across sources, which is the case |
| `uc_q7` | `plan-the-week-of-meals` (recipes, meal plan, shopping list) | covers | none: `Recipe`, `Menu` (the meal plan) and `ShoppingList` are classes on the chain |
| `uc_q8` | `hand-a-task-to-agents` (pull requests, check results, review, merge) | differs | the chain walks a sensor enclosure to a board order; the public case is a pull-request review that the arbora agents run, which medulla does not answer, so `uc_q8` stays an engine showcase of the same legacy number |

The three `partial` and `differs` rows are listed for owner sign-off: none changes a wire name, a hop table, a fixture count or a refusal code.

## uc_q1 (R040): leaked deploy token

Hops 21; INFERABLE hops [7, 8, 9]; MISSING hops in the `gap` fixture [14, 19]. Fixture `gap`: 25 nodes, 22 edges; fixture `full`: 25 nodes, 24 edges. Root classes for the authority seed: PublicCommit, ClosureRecord.

| Hop | From | Property | To | State in `gap` |
|---|---|---|---|---|
| 01 | PublicCommit | `reachesLeakedSecret` | LeakedSecret | EXISTS |
| 02 | LeakedSecret | `reachesDeployToken` | DeployToken | EXISTS |
| 03 | DeployToken | `reachesTokenScope` | TokenScope | EXISTS |
| 04 | TokenScope | `reachesVaultEntry` | VaultEntry | EXISTS |
| 05 | VaultEntry | `reachesServiceAccount` | ServiceAccount | EXISTS |
| 06 | ServiceAccount | `reachesIdentityRole` | IdentityRole | EXISTS |
| 07 | IdentityRole | `reachesRoleGrant` | RoleGrant | INFERABLE |
| 08 | RoleGrant | `reachesAppAssignment` | AppAssignment | INFERABLE |
| 09 | AppAssignment | `reachesGroupMembership` | GroupMembership | INFERABLE |
| 10 | GroupMembership | `reachesApplicationAccess` | ApplicationAccess | EXISTS |
| 11 | ApplicationAccess | `reachesExposedService` | ExposedService | EXISTS |
| 12 | ExposedService | `reachesServiceWorkload` | ServiceWorkload | EXISTS |
| 13 | ServiceWorkload | `reachesWorkloadHost` | WorkloadHost | EXISTS |
| 14 | WorkloadHost | `reachesDataStore` | DataStore | MISSING |
| 15 | DataStore | `reachesPersonalDataFlow` | PersonalDataFlow | EXISTS |
| 16 | PersonalDataFlow | `reachesFailedControl` | FailedControl | EXISTS |
| 17 | FailedControl | `reachesControlEvidence` | ControlEvidence | EXISTS |
| 18 | ControlEvidence | `reachesSecurityFinding` | SecurityFinding | EXISTS |
| 19 | SecurityFinding | `reachesIncident` | Incident | MISSING |
| 20 | Incident | `reachesRemediationTask` | RemediationTask | EXISTS |
| 21 | RemediationTask | `reachesClosureRecord` | ClosureRecord | EXISTS |

Checks: `owl_transitive_reachability` (native), `shacl_secret_owner_rotation_revocation` (native), `commit_path_integrity` (native).
Actions: `rotate_token_in_vault` (approvers: security_lead), `revoke_sessions_and_factors` (approvers: identity_owner;service_owner), `close_incident_with_evidence` (approvers: security_lead).

## uc_q2 (R041): merge-request commitment risk

Hops 22; INFERABLE hops none; MISSING hops in the `gap` fixture [12]. Fixture `gap`: 23 nodes, 21 edges; fixture `full`: 23 nodes, 22 edges. Root classes for the authority seed: MergeRequest, Notification.

| Hop | From | Property | To | State in `gap` |
|---|---|---|---|---|
| 01 | MergeRequest | `reachesIndexedChangeSet` | IndexedChangeSet | EXISTS |
| 02 | IndexedChangeSet | `reachesCodeEntity` | CodeEntity | EXISTS |
| 03 | CodeEntity | `reachesDataRead` | DataRead | EXISTS |
| 04 | DataRead | `reachesDataWrite` | DataWrite | EXISTS |
| 05 | DataWrite | `reachesDataStore` | DataStore | EXISTS |
| 06 | DataStore | `reachesSchema` | Schema | EXISTS |
| 07 | Schema | `reachesMigration` | Migration | EXISTS |
| 08 | Migration | `reachesService` | Service | EXISTS |
| 09 | Service | `reachesServiceDependency` | ServiceDependency | EXISTS |
| 10 | ServiceDependency | `reachesWorkload` | Workload | EXISTS |
| 11 | Workload | `reachesDeployment` | Deployment | EXISTS |
| 12 | Deployment | `reachesEndpoint` | Endpoint | MISSING |
| 13 | Endpoint | `reachesConsumer` | Consumer | EXISTS |
| 14 | Consumer | `reachesContract` | Contract | EXISTS |
| 15 | Contract | `reachesCommitment` | Commitment | EXISTS |
| 16 | Commitment | `reachesCommitmentOwner` | CommitmentOwner | EXISTS |
| 17 | CommitmentOwner | `reachesNotificationTarget` | NotificationTarget | EXISTS |
| 18 | NotificationTarget | `reachesAccountOwner` | AccountOwner | EXISTS |
| 19 | AccountOwner | `reachesIncident` | Incident | EXISTS |
| 20 | Incident | `reachesChangeRecord` | ChangeRecord | EXISTS |
| 21 | ChangeRecord | `reachesRolloutGate` | RolloutGate | EXISTS |
| 22 | RolloutGate | `reachesNotification` | Notification | EXISTS |

Checks: `lean_schema_invariant` (deferred), `shacl_commitment_owner_notification` (native).
Actions: `block_or_stage_rollout` (approvers: engineering_manager), `open_change_record` (approvers: service_owner), `notify_account_owners` (approvers: account_owner).

## uc_q3 (R042): gross-margin decomposition

Hops 21; INFERABLE hops none; MISSING hops in the `gap` fixture [9, 15]. Fixture `gap`: 22 nodes, 19 edges; fixture `full`: 22 nodes, 21 edges. Root classes for the authority seed: MarginDecomposition, LedgerEntry.

| Hop | From | Property | To | State in `gap` |
|---|---|---|---|---|
| 01 | MarginDecomposition | `reachesMarginPeriod` | MarginPeriod | EXISTS |
| 02 | MarginPeriod | `reachesInvoice` | Invoice | EXISTS |
| 03 | Invoice | `reachesInvoiceLine` | InvoiceLine | EXISTS |
| 04 | InvoiceLine | `reachesContract` | Contract | EXISTS |
| 05 | Contract | `reachesContractTerm` | ContractTerm | EXISTS |
| 06 | ContractTerm | `reachesVendor` | Vendor | EXISTS |
| 07 | Vendor | `reachesVendorPriceChange` | VendorPriceChange | EXISTS |
| 08 | VendorPriceChange | `reachesPriceList` | PriceList | EXISTS |
| 09 | PriceList | `reachesProject` | Project | MISSING |
| 10 | Project | `reachesProjectBudget` | ProjectBudget | EXISTS |
| 11 | ProjectBudget | `reachesProjectOverrun` | ProjectOverrun | EXISTS |
| 12 | ProjectOverrun | `reachesCostCenter` | CostCenter | EXISTS |
| 13 | CostCenter | `reachesCostEntry` | CostEntry | EXISTS |
| 14 | CostEntry | `reachesVarianceExplanation` | VarianceExplanation | EXISTS |
| 15 | VarianceExplanation | `reachesDocumentSpan` | DocumentSpan | MISSING |
| 16 | DocumentSpan | `reachesReport` | Report | EXISTS |
| 17 | Report | `reachesCreditNote` | CreditNote | EXISTS |
| 18 | CreditNote | `reachesRenegotiationTask` | RenegotiationTask | EXISTS |
| 19 | RenegotiationTask | `reachesApproval` | Approval | EXISTS |
| 20 | Approval | `reachesVarianceReport` | VarianceReport | EXISTS |
| 21 | VarianceReport | `reachesLedgerEntry` | LedgerEntry | EXISTS |

Checks: `shacl_invoice_contract_vendor` (native), `shacl_variance_cites_span` (native), `statistical_margin_cross_validation` (deferred).
Actions: `draft_credit_notes` (approvers: cfo), `schedule_vendor_renegotiation` (approvers: procurement_lead), `file_variance_report` (approvers: cfo).

## uc_q4 (R043): application retirement breakage

Hops 17; INFERABLE hops [5]; MISSING hops in the `gap` fixture [8]. Fixture `gap`: 19 nodes, 17 edges; fixture `full`: 19 nodes, 18 edges. Root classes for the authority seed: Application, Evidence.

| Hop | From | Property | To | State in `gap` |
|---|---|---|---|---|
| 01 | Application | `reachesApplicationService` | ApplicationService | EXISTS |
| 02 | ApplicationService | `reachesBusinessProcess` | BusinessProcess | EXISTS |
| 03 | BusinessProcess | `reachesProcessStep` | ProcessStep | EXISTS |
| 04 | ProcessStep | `reachesPersonalDataFlow` | PersonalDataFlow | EXISTS |
| 05 | PersonalDataFlow | `reachesLawfulBasis` | LawfulBasis | INFERABLE |
| 06 | LawfulBasis | `reachesControl` | Control | EXISTS |
| 07 | Control | `reachesControlOwner` | ControlOwner | EXISTS |
| 08 | ControlOwner | `reachesContract` | Contract | MISSING |
| 09 | Contract | `reachesContractParty` | ContractParty | EXISTS |
| 10 | ContractParty | `reachesPerson` | Person | EXISTS |
| 11 | Person | `reachesTeam` | Team | EXISTS |
| 12 | Team | `reachesRole` | Role | EXISTS |
| 13 | Role | `reachesDecommissionPlan` | DecommissionPlan | EXISTS |
| 14 | DecommissionPlan | `reachesPlanStep` | PlanStep | EXISTS |
| 15 | PlanStep | `reachesApproval` | Approval | EXISTS |
| 16 | Approval | `reachesNotification` | Notification | EXISTS |
| 17 | Notification | `reachesEvidence` | Evidence | EXISTS |

Checks: `shacl_flow_keeps_lawful_basis` (native), `owl_application_service_process_vocabulary` (native).
Actions: `draft_decommission_plan` (approvers: application_owner;compliance_officer), `repoint_processes_and_retire_applications` (approvers: process_owner;identity_owner).

## uc_q5 (R044): wildfire approaching the sites

Hops 32; INFERABLE hops [10, 11]; MISSING hops in the `gap` fixture [20, 27]. Fixture `gap`: 35 nodes, 32 edges; fixture `full`: 35 nodes, 34 edges. Root classes for the authority seed: FireDetection, SealedPlan.

| Hop | From | Property | To | State in `gap` |
|---|---|---|---|---|
| 01 | FireDetection | `reachesFireFront` | FireFront | EXISTS |
| 02 | FireFront | `reachesWindForecast` | WindForecast | EXISTS |
| 03 | WindForecast | `reachesImageryRevisit` | ImageryRevisit | EXISTS |
| 04 | ImageryRevisit | `reachesSatellite` | Satellite | EXISTS |
| 05 | Satellite | `reachesSatellitePass` | SatellitePass | EXISTS |
| 06 | SatellitePass | `reachesFirePrediction` | FirePrediction | EXISTS |
| 07 | FirePrediction | `reachesPathOverlay` | PathOverlay | EXISTS |
| 08 | PathOverlay | `reachesCorridor` | Corridor | EXISTS |
| 09 | Corridor | `reachesSite` | Site | EXISTS |
| 10 | Site | `reachesBuilding` | Building | INFERABLE |
| 11 | Building | `reachesAirHandlingUnit` | AirHandlingUnit | INFERABLE |
| 12 | AirHandlingUnit | `reachesAirHandlingState` | AirHandlingState | EXISTS |
| 13 | AirHandlingState | `reachesEvacuationRoute` | EvacuationRoute | EXISTS |
| 14 | EvacuationRoute | `reachesRouteSegment` | RouteSegment | EXISTS |
| 15 | RouteSegment | `reachesRouteClosure` | RouteClosure | EXISTS |
| 16 | RouteClosure | `reachesPerson` | Person | EXISTS |
| 17 | Person | `reachesContact` | Contact | EXISTS |
| 18 | Contact | `reachesNotificationTarget` | NotificationTarget | EXISTS |
| 19 | NotificationTarget | `reachesNotification` | Notification | EXISTS |
| 20 | Notification | `reachesWorkload` | Workload | MISSING |
| 21 | Workload | `reachesHost` | Host | EXISTS |
| 22 | Host | `reachesHostCapacity` | HostCapacity | EXISTS |
| 23 | HostCapacity | `reachesCapacityConstraint` | CapacityConstraint | EXISTS |
| 24 | CapacityConstraint | `reachesMigrationPlan` | MigrationPlan | EXISTS |
| 25 | MigrationPlan | `reachesCluster` | Cluster | EXISTS |
| 26 | Cluster | `reachesRegion` | Region | EXISTS |
| 27 | Region | `reachesFacility` | Facility | MISSING |
| 28 | Facility | `reachesFacilityOwner` | FacilityOwner | EXISTS |
| 29 | FacilityOwner | `reachesSafetyOfficer` | SafetyOfficer | EXISTS |
| 30 | SafetyOfficer | `reachesSiteProtectionPlan` | SiteProtectionPlan | EXISTS |
| 31 | SiteProtectionPlan | `reachesProtectionAction` | ProtectionAction | EXISTS |
| 32 | ProtectionAction | `reachesSealedPlan` | SealedPlan | EXISTS |

Checks: `owl_geospatial_classification` (native), `shacl_site_route_air_notification` (native), `statistical_protection_ranking` (deferred).
Actions: `recirculate_air_handling` (approvers: facilities_owner;safety_officer), `move_workloads_off_hosts` (approvers: sre_on_call), `notify_and_close_corridor` (approvers: safety_officer).

## uc_q7 (R045): family reunion plan

Hops 15; INFERABLE hops none; MISSING hops in the `gap` fixture [6]. Fixture `gap`: 16 nodes, 14 edges; fixture `full`: 16 nodes, 15 edges. Root classes for the authority seed: FamilyTree, Plan.

| Hop | From | Property | To | State in `gap` |
|---|---|---|---|---|
| 01 | FamilyTree | `reachesPerson` | Person | EXISTS |
| 02 | Person | `reachesContact` | Contact | EXISTS |
| 03 | Contact | `reachesInvitation` | Invitation | EXISTS |
| 04 | Invitation | `reachesPhoto` | Photo | EXISTS |
| 05 | Photo | `reachesAlbum` | Album | EXISTS |
| 06 | Album | `reachesRecipe` | Recipe | MISSING |
| 07 | Recipe | `reachesDiet` | Diet | EXISTS |
| 08 | Diet | `reachesMenu` | Menu | EXISTS |
| 09 | Menu | `reachesShoppingList` | ShoppingList | EXISTS |
| 10 | ShoppingList | `reachesTravelNote` | TravelNote | EXISTS |
| 11 | TravelNote | `reachesTrip` | Trip | EXISTS |
| 12 | Trip | `reachesDateOption` | DateOption | EXISTS |
| 13 | DateOption | `reachesVenue` | Venue | EXISTS |
| 14 | Venue | `reachesBudget` | Budget | EXISTS |
| 15 | Budget | `reachesPlan` | Plan | EXISTS |

Checks: `shacl_invitee_contact_diet_travel` (native), `statistical_date_menu_ranking` (deferred).
Actions: `send_invitations` (approvers: family_host), `build_shared_album` (approvers: album_owner), `write_shopping_list` (approvers: family_host).

## uc_q8 (R046): sensor enclosure and board

Hops 7; INFERABLE hops none; MISSING hops in the `gap` fixture none. Fixture `gap`: 8 nodes, 6 edges (negative variant: hop 04 removed); fixture `full`: 8 nodes, 7 edges. Root classes for the authority seed: SensorRequirement, Receipt.

| Hop | From | Property | To | State in `gap` |
|---|---|---|---|---|
| 01 | SensorRequirement | `reachesCadDesign` | CadDesign | EXISTS |
| 02 | CadDesign | `reachesFitShape` | FitShape | EXISTS |
| 03 | FitShape | `reachesBuildabilityShape` | BuildabilityShape | EXISTS |
| 04 | BuildabilityShape | `reachesBoardSelection` | BoardSelection | EXISTS (MISSING in the negative variant) |
| 05 | BoardSelection | `reachesVendorRanking` | VendorRanking | EXISTS |
| 06 | VendorRanking | `reachesOrder` | Order | EXISTS |
| 07 | Order | `reachesReceipt` | Receipt | EXISTS |

Checks: `shacl_fit_buildability` (native), `statistical_vendor_ranking` (deferred).
Actions: `order_parts` (approvers: maker).

## uc_q9 (R047): fifteen thousand acres

Hops 39; INFERABLE hops [12, 13, 14]; MISSING hops in the `gap` fixture [25, 31, 36]. Fixture `gap`: 43 nodes, 39 edges; fixture `full`: 43 nodes, 42 edges. Root classes for the authority seed: ParcelRecord, Signature.

| Hop | From | Property | To | State in `gap` |
|---|---|---|---|---|
| 01 | ParcelRecord | `reachesTitleRecord` | TitleRecord | EXISTS |
| 02 | TitleRecord | `reachesZoningRecord` | ZoningRecord | EXISTS |
| 03 | ZoningRecord | `reachesWatershed` | Watershed | EXISTS |
| 04 | Watershed | `reachesFloodExposure` | FloodExposure | EXISTS |
| 05 | FloodExposure | `reachesFloodClass` | FloodClass | EXISTS |
| 06 | FloodClass | `reachesInsuranceCost` | InsuranceCost | EXISTS |
| 07 | InsuranceCost | `reachesDrainageCost` | DrainageCost | EXISTS |
| 08 | DrainageCost | `reachesUtilityAccess` | UtilityAccess | EXISTS |
| 09 | UtilityAccess | `reachesUtility` | Utility | EXISTS |
| 10 | Utility | `reachesPermitRequirement` | PermitRequirement | EXISTS |
| 11 | PermitRequirement | `reachesPermitPacket` | PermitPacket | EXISTS |
| 12 | PermitPacket | `reachesPermit` | Permit | INFERABLE |
| 13 | Permit | `reachesCounterparty` | Counterparty | INFERABLE |
| 14 | Counterparty | `reachesOutreachContact` | OutreachContact | INFERABLE |
| 15 | OutreachContact | `reachesOutreachRecord` | OutreachRecord | EXISTS |
| 16 | OutreachRecord | `reachesLandowner` | Landowner | EXISTS |
| 17 | Landowner | `reachesParcel` | Parcel | EXISTS |
| 18 | Parcel | `reachesParcelUse` | ParcelUse | EXISTS |
| 19 | ParcelUse | `reachesHomesUse` | HomesUse | EXISTS |
| 20 | HomesUse | `reachesCommercialUse` | CommercialUse | EXISTS |
| 21 | CommercialUse | `reachesSolarUse` | SolarUse | EXISTS |
| 22 | SolarUse | `reachesFarmlandUse` | FarmlandUse | EXISTS |
| 23 | FarmlandUse | `reachesConservationUse` | ConservationUse | EXISTS |
| 24 | ConservationUse | `reachesPhase` | Phase | EXISTS |
| 25 | Phase | `reachesPhasePlan` | PhasePlan | MISSING |
| 26 | PhasePlan | `reachesCostProjection` | CostProjection | EXISTS |
| 27 | CostProjection | `reachesEarnProjection` | EarnProjection | EXISTS |
| 28 | EarnProjection | `reachesRiskProjection` | RiskProjection | EXISTS |
| 29 | RiskProjection | `reachesHorizon30Year` | Horizon30Year | EXISTS |
| 30 | Horizon30Year | `reachesScenario` | Scenario | EXISTS |
| 31 | Scenario | `reachesAssumption` | Assumption | MISSING |
| 32 | Assumption | `reachesSource` | Source | EXISTS |
| 33 | Source | `reachesEvidence` | Evidence | EXISTS |
| 34 | Evidence | `reachesDueDiligenceTask` | DueDiligenceTask | EXISTS |
| 35 | DueDiligenceTask | `reachesTaskOwner` | TaskOwner | EXISTS |
| 36 | TaskOwner | `reachesBoard` | Board | MISSING |
| 37 | Board | `reachesApproval` | Approval | EXISTS |
| 38 | Approval | `reachesPlannerOfRecord` | PlannerOfRecord | EXISTS |
| 39 | PlannerOfRecord | `reachesSignature` | Signature | EXISTS |

Checks: `owl_parcel_flood_insurance_inference` (native), `shacl_parcel_title_zoning_flood_utility` (native), `shex_parcel_permit_record_shapes` (native), `statistical_use_phasing_ranking` (deferred).
Actions: `write_phased_plan` (approvers: landowner_board;planner_of_record), `open_due_diligence_tasks` (approvers: due_diligence_lead), `draft_permit_packets` (approvers: permit_owner).
