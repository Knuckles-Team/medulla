# MEDULLA-ORCH-VOCAB — Data model

This file names the records and graph terms that the rows add. Each entity has one owner file.

## Entities

### Ontology terms

- Owner: `crates/medulla-core/ontology/orchestration-v1.ttl`, `swarm_topology-v1.ttl`, `capability-v1.ttl` and `sdd-v1.ttl`.
- Rule: a term has one declaration with its domain and range; shapes in the matching `.shapes.ttl` file constrain it.

### RunTrace and StepRecord

- Fields: harness counters, `:terminationReason`, `:runModel`, `:runTaskClass`, `:appliedHarnessConfig`; each step has `step_index`, `kind` and three digests.
- Owner: `crates/medulla-result-types/src/outcome_bundle.rs`.
- Rule: digests come from the one `step_digest` recipe.

### RunObservationWindow and DurableUnit

- Fields: revisioned window with measured-or-unknown fields; a unit with `run_id`, closed `status` and artifact refs.
- Owner: `crates/medulla-work-types/src/run_observation.rs` and `crates/medulla-types/src/durable_unit.rs`.
- Relation: both link to a `:RunTrace`.

### EvolutionProgress and the evolution answer

- Node: `node_type = "EvolutionProgress"` with `:proposalId`, `:proposalRevision`, `:promptVersionId`, `:promptRevision`, `:metricWindowId`, `:metricWindowRevision`, `:sourceRunIds` (JSON array in run order) and `:observedAtMs`; written by the harness producer (MERISTEM-HARNESS-CYCLE-R064).
- Records: `EvolutionTraceQuery`, `EvolutionProgress`, `EvolutionTraceAnswer`, `EvolutionMetric`, and the `Copy` classifications `AnswerState` and `MetricState`.
- Owner: `crates/medulla-mutation-types-harness-metrics/src/evolution_metrics.rs` (MEDULLA-ORCH-VOCAB-R010.100).
- Relation: a source run id is the node id of a `:RunTrace`; the prompt identity is a `ProgramRevision` node (`program_ref`, `revision`, `content_digest`).

### A2A card membership

- Source: an `AgentComponentEntry` of kind `A2aAgentCard`, with the optional `agent_kind` attribute (an `:AgentKind` IRI).
- Triples: `a :A2AAgentCard`, `:memberOfLibrary`, `:providesCapability` per declared capability, `:hasAgentKind`.
- Owner: `crates/medulla-h-admin-content/src/agent_library_projection/map.rs` (`project_component`, MEDULLA-ORCH-VOCAB-R003.6).

### Definition records

- Records: `PromptTemplate`, `WorkflowPattern`, `OrgChart`, `AgentTwin`, `AgentInstance`, `TeamConfig`, `CapabilityGap`.
- Owner: `crates/medulla-work-types-orchestration/src/orchestration/`.
- Relation: a stored definition is a revision of the subject named in `MEDULLA-DECISION-ENGINE-R805.10`.

### Harness components and lessons

- Records: `HarnessComponentVersion`, `AdoptedHarness`, `HarnessContrast`, `HarnessLesson`.
- Owner: `crates/medulla-work-types-orchestration/src/orchestration/mod.rs` and `improvement.rs`.
- Relation: every admitted version stays readable as a node; a version or an adoption becomes current only by a champion pointer move (`champion:definition:harness_component:<component_id>`, `champion:definition:harness_bundle:<agent_ref>:<task_class>`, R801.7), and the pointer history is the supersession provenance. Lessons keep their write-time supersession.

### PolicyRule and PolicyCandidate

- Fields: rule id, scope, closed severity, source reference with span, clause digest, status.
- Owner: `crates/medulla-types/src/policy_document.rs`.
- Relation: activation moves the `GovernedSet` pointer of the repository.

## State machine types

- Rows `MEDULLA-ORCH-VOCAB-R811`, `MEDULLA-ORCH-VOCAB-R812`, `MEDULLA-ORCH-VOCAB-R813`: each machine type stores one state field and exposes one `apply` (or `step`) function that returns `TransitionRefused` for an illegal transition.
- Deleted fields: the dual-truth flags and literals named in the rows (for example `terminal`, `tombstone`, `reclaimed`, `cancel_requested`, `active`, `revoked`, `destination_installed`).

### State machine fields

- `WorkItemMachine`. States: `Submitted`, `Ready`, `Leased`, `Running`, `Succeeded`, `Failed`, `Cancelled`, `DeadLetter`. Persisted state: `status` (stored text of `WorkItemStatus`, `crates/medulla-work-types-orchestration/src/work_item_read.rs:88`). `is_terminal` and `lease_is_live(now)` are derived.

## DMN vocabulary

Owner: MEDULLA-ORCH-VOCAB-R014.3. The lane copies these triples verbatim. Counts: 8 core-foundation triples, 69 module triples (2 header), 32 shape triples.

Append to `crates/medulla-core/ontology/core-foundation-v1.ttl`:

```turtle
:DecisionLogic a owl:Class ;
    rdfs:label "Decision Logic" ;
    rdfs:comment "Governed logic that derives a decision outcome from inputs, such as a decision table." ;
    rdfs:subClassOf :Policy .

:DecisionRule a owl:Class ;
    rdfs:label "Decision Rule" ;
    rdfs:comment "One rule of a decision logic: conditions over inputs and the outcome they select." ;
    rdfs:subClassOf :Policy .
```

`crates/medulla-core/ontology/dmn-v1.ttl`:

```turtle
@prefix : <https://knuckles-team.github.io/ontology/core#> .
@prefix owl: <http://www.w3.org/2002/07/owl#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .

<https://knuckles-team.github.io/ontology/dmn-v1> a owl:Ontology ;
    rdfs:label "DMN decision classes" .

:DmnDecisionRequirements a owl:Class ;
    rdfs:label "DMN Decision Requirements" ;
    rdfs:comment "A DMN decision requirements graph: the decisions and input data of one model." ;
    rdfs:subClassOf :DecisionLogic .

:DmnDecision a owl:Class ;
    rdfs:label "DMN Decision" ;
    rdfs:comment "One DMN decision: it derives an output from its inputs and the decisions it requires." ;
    rdfs:subClassOf :DecisionLogic .

:DmnDecisionTable a owl:Class ;
    rdfs:label "DMN Decision Table" ;
    rdfs:comment "The decision logic of one decision as ordered rules over input and output clauses." ;
    rdfs:subClassOf :DecisionLogic .

:DmnRule a owl:Class ;
    rdfs:label "DMN Rule" ;
    rdfs:comment "One row of a decision table: an input entry per input clause and an output entry per output clause." ;
    rdfs:subClassOf :DecisionRule .

:DmnInputClause a owl:Class ;
    rdfs:label "DMN Input Clause" ;
    rdfs:comment "One input column of a decision table." ;
    rdfs:subClassOf :Concept .

:DmnOutputClause a owl:Class ;
    rdfs:label "DMN Output Clause" ;
    rdfs:comment "One output column of a decision table." ;
    rdfs:subClassOf :Concept .

:DmnInputData a owl:Class ;
    rdfs:label "DMN Input Data" ;
    rdfs:comment "A named input a decision requires." ;
    rdfs:subClassOf :Concept .

:dmnHitPolicy a owl:DatatypeProperty ;
    rdfs:label "dmnHitPolicy" ;
    rdfs:comment "The hit policy of a decision table: UNIQUE, FIRST, PRIORITY, ANY, COLLECT, RULE ORDER or OUTPUT ORDER. The dmn shapes close the set." ;
    rdfs:domain :DmnDecisionTable ;
    rdfs:range xsd:string .

:dmnAggregation a owl:DatatypeProperty ;
    rdfs:label "dmnAggregation" ;
    rdfs:comment "The aggregation of a COLLECT decision table: SUM, MIN, MAX or COUNT. The dmn shapes close the set." ;
    rdfs:domain :DmnDecisionTable ;
    rdfs:range xsd:string .

:dmnInputEntry a owl:DatatypeProperty ;
    rdfs:label "dmnInputEntry" ;
    rdfs:comment "One input entry of a rule, as its expression text, kept verbatim." ;
    rdfs:domain :DmnRule ;
    rdfs:range xsd:string .

:dmnOutputEntry a owl:DatatypeProperty ;
    rdfs:label "dmnOutputEntry" ;
    rdfs:comment "One output entry of a rule, as its expression text, kept verbatim." ;
    rdfs:domain :DmnRule ;
    rdfs:range xsd:string .

:dmnTypeRef a owl:DatatypeProperty ;
    rdfs:label "dmnTypeRef" ;
    rdfs:comment "The declared type name of a clause or an input data, kept verbatim." ;
    rdfs:range xsd:string .

:dmnRuleIndex a owl:DatatypeProperty ;
    rdfs:label "dmnRuleIndex" ;
    rdfs:comment "The zero-based position of a rule in its decision table." ;
    rdfs:domain :DmnRule ;
    rdfs:range xsd:nonNegativeInteger .

:dmnRequiresDecision a owl:ObjectProperty ;
    rdfs:label "dmnRequiresDecision" ;
    rdfs:comment "A decision requires the output of another decision." ;
    rdfs:domain :DmnDecision ;
    rdfs:range :DmnDecision .

:dmnRequiresInput a owl:ObjectProperty ;
    rdfs:label "dmnRequiresInput" ;
    rdfs:comment "A decision requires an input data." ;
    rdfs:domain :DmnDecision ;
    rdfs:range :DmnInputData .
```

`crates/medulla-core/ontology/dmn-v1.shapes.ttl`:

```turtle
@prefix : <https://knuckles-team.github.io/ontology/core#> .
@prefix sh: <http://www.w3.org/ns/shacl#> .

:DmnDecisionTableShape a sh:NodeShape ;
    sh:targetClass :DmnDecisionTable ;
    sh:property [
        sh:path :dmnHitPolicy ;
        sh:maxCount 1 ;
        sh:in ( "UNIQUE" "FIRST" "PRIORITY" "ANY" "COLLECT" "RULE ORDER" "OUTPUT ORDER" ) ;
    ] ;
    sh:property [
        sh:path :dmnAggregation ;
        sh:maxCount 1 ;
        sh:in ( "SUM" "MIN" "MAX" "COUNT" ) ;
    ] .
```

## State machine: governed-action

Owner: `GovernedActionState::apply` in `crates/medulla-work-types/src/governed_action.rs` (MEDULLA-ORCH-VOCAB-R821.2, planned). Stored field: the `state` of the `governed_action` record (MEDULLA-ORCH-VOCAB-R821.4).

| From | Event | To |
|---|---|---|
| Proposed | preview | Previewed |
| Proposed | withdraw | Withdrawn |
| Previewed | withdraw | Withdrawn |
| Proposed | expire | Expired |
| Previewed | expire | Expired |
| Approved | expire | Expired |
| Previewed | approve | Approved |
| Previewed | approve | Previewed |
| Previewed | deny | Denied |
| Approved | begin | Executing |
| Executing | finish_ok | Applied |
| Executing | finish_err | Failed |
| Approved | revoke | Revoked |
| Applied | revoke | Revoked |

Initial: Proposed
Terminal: Denied, Withdrawn, Expired, Failed, Revoked; Applied is terminal for a kind that is not revocable
Refusal: TRANSITION_REFUSED
Illegal pairs: Proposed+approve, Proposed+deny, Proposed+begin, Proposed+finish_ok, Proposed+finish_err, Proposed+revoke, Previewed+preview, Previewed+begin, Previewed+finish_ok, Previewed+finish_err, Previewed+revoke, Approved+preview, Approved+approve, Approved+deny, Approved+withdraw, Approved+finish_ok, Approved+finish_err, Denied+preview, Denied+approve, Denied+deny, Denied+withdraw, Denied+expire, Denied+begin, Denied+finish_ok, Denied+finish_err, Denied+revoke, Withdrawn+preview, Withdrawn+approve, Withdrawn+deny, Withdrawn+withdraw, Withdrawn+expire, Withdrawn+begin, Withdrawn+finish_ok, Withdrawn+finish_err, Withdrawn+revoke, Expired+preview, Expired+approve, Expired+deny, Expired+withdraw, Expired+expire, Expired+begin, Expired+finish_ok, Expired+finish_err, Expired+revoke, Executing+preview, Executing+approve, Executing+deny, Executing+withdraw, Executing+expire, Executing+begin, Executing+revoke, Applied+preview, Applied+approve, Applied+deny, Applied+withdraw, Applied+expire, Applied+begin, Applied+finish_ok, Applied+finish_err, Failed+preview, Failed+approve, Failed+deny, Failed+withdraw, Failed+expire, Failed+begin, Failed+finish_ok, Failed+finish_err, Failed+revoke, Revoked+preview, Revoked+approve, Revoked+deny, Revoked+withdraw, Revoked+expire, Revoked+begin, Revoked+finish_ok, Revoked+finish_err, Revoked+revoke

The two `Previewed` + `approve` edges differ by the guard `quorum_met`. A pair is illegal when no edge names it, whatever the guard. An executor that stops in `Executing` takes `finish_err` with reason `executor_lost` after `execute_deadline_s`.

### GovernedActionKind and GovernedAction fields

- `GovernedActionKind`: kind, owner, effect_class (`registry_extend`, `config_write`, `external_write`, `destructive`, `financial`, `credential`, `access_grant`), approver_rule (`proposer_confirm`, `distinct_approver`, `quorum(n)`, `by_reference(parent_kind)`) with roles, self_approval (`none`, `console_reauth`, `sole_operator_reauth`), scope (`tenant`, `engine`), pending_ttl_s, execute_deadline_s, revocable, params_schema, preview, executor, secret_bearing, revision.
- `GovernedAction`: action_id, tenant, kind, kind_revision, params, bound_digest, preview_digest, proposed_by, state, approvals, expires_at, covers, result_ref, revision, idempotency_key.
- `GovernedActionEvent`: action_id, sequence, from, event, to, principal, role, at, bound_digest, reason, refusal.
