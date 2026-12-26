# MEDULLA-CQ-NETWORK — Implementation tasks

Governing spec: [spec.md](spec.md). Design: [plan.md](plan.md). Rows: [requirements.md](requirements.md).

Each task line reads `- [ ] T001 [P] [US1] <ID>-R012.4 description`. Tasks run producer first.

## Phase 1 — the three questions

- [ ] T001 [US1] MEDULLA-CQ-NETWORK-R001 Which network fits this device, why this one, and what is proved about it (rollup)
- [ ] T002 [US1] MEDULLA-CQ-NETWORK-R001.1 Which network fits this sensor board
  - Files: `crates/medulla-handler-sparql/src/rdf/network_design.rs` (new: `crates/medulla-handler-sparql/src/rdf/network_design.rs`, the read arm), `crates/medulla-handler-sparql/src/rdf/dispatch.rs`, `crates/medulla-capabilities/src/error_routing.rs`, `crates/medulla-method-contract/src/contract/server_error_code.rs`, `crates/medulla-plan/benches/thresholds.json`, `tests/network/test_network_cq_served.py` (new: `tests/network/test_network_cq_served.py`), `tests/network/_design_fixture.py` (new: `tests/network/_design_fixture.py`), `tests/network` (new: `tests/network`)
  - Types: `pub fn handle_network_question(graph: &GraphCore, q: NetworkQuestion, machine_id: &str) -> Result<NetworkAnswer, DesignError>` in `network_design.rs`; `pub enum NetworkQuestion { Fits, Why, Proved }`; the answer structs `FitAnswer`, `WhyAnswer` and `ProvedAnswer` are the response types of `crates/medulla-query-types/src/network_wire.rs` (new: `crates/medulla-query-types/src/network_wire.rs`) named in `contracts/design-record-view.md`.
  - Wire: served `UnifiedQuery` carrying a UQL statement (the engine serves UQL through `Method::Uql`, scope `query:unified`); the request holds `machine_id: String`, the response holds the answer fields of `contracts/design-record-view.md`, serde names in snake_case. Wire change: no (a new read arm behind the existing method).
  - Refusal triggers: DESIGN_RECORD_NOT_FOUND: no `DesignRecord` node of the caller's tenant has `machine_id` equal to `$machine_id` (declared in `crates/medulla-method-contract/src/contract/server_error_code.rs`). The UQL clause `REQUIRE NONEMPTY 'DESIGN_RECORD_NOT_FOUND'` raises it.
  - Machine: n/a: the question reads a record whose lifecycle `MEDULLA-NETWORK-DESIGN-R001.8` owns and changes none.
  - Storage: n/a: the question reads `DesignRecord` nodes and writes nothing. Migration: none.
  - Flags: no cargo feature; the arm is in the default server build and every profile that includes `medulla-handler-sparql`; no knob.
  - Semantics: concurrency: one snapshot read, no lock taken; idempotency: the same record and question give identical bytes, with no key because nothing is written; durability: nothing is written, so no disk state changes when the call returns.
  - Limits: p99 at most 50 ms over 1000 records (bench `network/cq_fit`); at most 64 candidates and 6 requirements per record; a record over 64 candidates refuses at write time under `MEDULLA-NETWORK-DESIGN-R001.9`, never here.
  - Observability: metric `medulla_network_cq_total{question,outcome}` incremented once per call, log line `network_cq_answered` with fields `question`, `machine_id`, `outcome`, trace event `network.cq` on the `UnifiedQuery` span.
  - Security: requires scope `query:unified`; the read keeps the caller's tenant: a record of another tenant reads as absent and refuses `DESIGN_RECORD_NOT_FOUND`, never as denied.
  - Out of scope: the writes of a record (`MEDULLA-NETWORK-DESIGN-R001.9`); the elimination reasons (`MEDULLA-CQ-NETWORK-R001.2`); the claim list (`MEDULLA-CQ-NETWORK-R001.3`); the reading view (`OVERSTORY-DECIDE-R013.1`).
  - Docs: `specs/network-competency/contracts/design-record-view.md` (response fields) and `specs/network-competency/quickstart.md` (the three queries).
  - Accept: `pytest tests/network/test_network_cq_served.py -q -k which_network`, `cargo nextest run -p medulla-handler-sparql network_design` and `cargo bench -p medulla-plan --bench thresholds -- network/cq_fit`.
- [ ] T003 [US1] MEDULLA-CQ-NETWORK-R001.2 Why this one and why the others were dropped
  - Files: `crates/medulla-handler-sparql/src/rdf/network_design.rs` (new: `crates/medulla-handler-sparql/src/rdf/network_design.rs`, the read arm), `crates/medulla-handler-sparql/src/rdf/dispatch.rs`, `crates/medulla-capabilities/src/error_routing.rs`, `crates/medulla-method-contract/src/contract/server_error_code.rs`, `crates/medulla-plan/benches/thresholds.json`, `tests/network/test_network_cq_served.py` (new: `tests/network/test_network_cq_served.py`), `tests/network/_design_fixture.py` (new: `tests/network/_design_fixture.py`), `tests/network` (new: `tests/network`)
  - Types: `pub fn handle_network_question(graph: &GraphCore, q: NetworkQuestion, machine_id: &str) -> Result<NetworkAnswer, DesignError>` in `network_design.rs`; `pub enum NetworkQuestion { Fits, Why, Proved }`; the answer structs `FitAnswer`, `WhyAnswer` and `ProvedAnswer` are the response types of `crates/medulla-query-types/src/network_wire.rs` (new: `crates/medulla-query-types/src/network_wire.rs`) named in `contracts/design-record-view.md`.
  - Wire: served `UnifiedQuery` carrying a UQL statement (the engine serves UQL through `Method::Uql`, scope `query:unified`); the request holds `machine_id: String`, the response holds the answer fields of `contracts/design-record-view.md`, serde names in snake_case. Wire change: no (a new read arm behind the existing method).
  - Refusal triggers: DESIGN_RECORD_NOT_FOUND: no `DesignRecord` node of the caller's tenant has `machine_id` equal to `$machine_id` (declared in `crates/medulla-method-contract/src/contract/server_error_code.rs`).
  - Machine: n/a: the question reads a record whose lifecycle `MEDULLA-NETWORK-DESIGN-R001.8` owns and changes none.
  - Storage: n/a: the question reads `DesignRecord` nodes and writes nothing. Migration: none.
  - Flags: no cargo feature; the arm is in the default server build and every profile that includes `medulla-handler-sparql`; no knob.
  - Semantics: concurrency: one snapshot read, no lock taken; idempotency: the same record and question give identical bytes, with no key because nothing is written; durability: nothing is written, so no disk state changes when the call returns.
  - Limits: p99 at most 50 ms over 1000 records (bench `network/cq_why`); at most 64 dropped candidates and 6 eliminations per candidate are returned, in ascending candidate digest order.
  - Observability: metric `medulla_network_cq_total{question,outcome}` incremented once per call, log line `network_cq_answered` with fields `question`, `machine_id`, `outcome`, trace event `network.cq` on the `UnifiedQuery` span.
  - Security: requires scope `query:unified`; the read keeps the caller's tenant: a record of another tenant reads as absent and refuses `DESIGN_RECORD_NOT_FOUND`, never as denied.
  - Out of scope: the choice of candidates (`MEDULLA-NETWORK-DESIGN-R001.6`); the claim list (`MEDULLA-CQ-NETWORK-R001.3`).
  - Docs: `specs/network-competency/contracts/design-record-view.md` (response fields) and `specs/network-competency/quickstart.md` (the three queries).
  - Accept: `pytest tests/network/test_network_cq_served.py -q -k why_lists`, `cargo nextest run -p medulla-handler-sparql network_design` and `cargo bench -p medulla-plan --bench thresholds -- network/cq_why`.
- [ ] T004 [US1] MEDULLA-CQ-NETWORK-R001.3 What is proved, checked, tested, assumed, trusted or measured about it
  - Files: `crates/medulla-handler-sparql/src/rdf/network_design.rs` (new: `crates/medulla-handler-sparql/src/rdf/network_design.rs`, the read arm), `crates/medulla-handler-sparql/src/rdf/dispatch.rs`, `crates/medulla-capabilities/src/error_routing.rs`, `crates/medulla-method-contract/src/contract/server_error_code.rs`, `crates/medulla-plan/benches/thresholds.json`, `tests/network/test_network_cq_served.py` (new: `tests/network/test_network_cq_served.py`), `tests/network/_design_fixture.py` (new: `tests/network/_design_fixture.py`), `tests/network` (new: `tests/network`), `crates/medulla-epistemic/src/claims.rs` (reused through `ProvenClaims`)
  - Types: `pub fn handle_network_question(graph: &GraphCore, q: NetworkQuestion, machine_id: &str) -> Result<NetworkAnswer, DesignError>` in `network_design.rs`; `pub enum NetworkQuestion { Fits, Why, Proved }`; the answer structs `FitAnswer`, `WhyAnswer` and `ProvedAnswer` are the response types of `crates/medulla-query-types/src/network_wire.rs` (new: `crates/medulla-query-types/src/network_wire.rs`) named in `contracts/design-record-view.md`.
  - Wire: served `UnifiedQuery` carrying a UQL statement (the engine serves UQL through `Method::Uql`, scope `query:unified`); the request holds `machine_id: String`, the response holds the answer fields of `contracts/design-record-view.md`, serde names in snake_case. Wire change: no (a new read arm behind the existing method).
  - Refusal triggers: DESIGN_RECORD_NOT_FOUND: no `DesignRecord` node of the caller's tenant has `machine_id` equal to `$machine_id` (declared in `crates/medulla-method-contract/src/contract/server_error_code.rs`).
  - Machine: n/a: the question reads a record whose lifecycle `MEDULLA-NETWORK-DESIGN-R001.8` owns and changes none.
  - Storage: n/a: the question reads `DesignRecord` nodes and writes nothing. Migration: none.
  - Flags: no cargo feature; the arm is in the default server build and every profile that includes `medulla-handler-sparql`; no knob.
  - Semantics: concurrency: one snapshot read, no lock taken; idempotency: the same record and question give identical bytes, with no key because nothing is written; durability: nothing is written, so no disk state changes when the call returns.
  - Limits: p99 at most 80 ms over 1000 records (bench `network/cq_proved`); at most 100 claims per record are returned, matching the `limit` default of `ClaimOp::ProvenClaims`.
  - Observability: metric `medulla_network_cq_total{question,outcome}` incremented once per call, log line `network_cq_answered` with fields `question`, `machine_id`, `outcome`, trace event `network.cq` on the `UnifiedQuery` span.
  - Security: requires scope `query:unified`; the read keeps the caller's tenant: a record of another tenant reads as absent and refuses `DESIGN_RECORD_NOT_FOUND`, never as denied.
  - Out of scope: the claim write path and the phrase table (`MEDULLA-NETWORK-DESIGN-R002.2`); the checker itself (`MEDULLA-LEAN-JUSTIFICATION-R012`).
  - Docs: `specs/network-competency/contracts/design-record-view.md` (response fields) and `specs/network-competency/quickstart.md` (the three queries).
  - Accept: `pytest tests/network/test_network_cq_served.py -q -k proved_lists`, `cargo nextest run -p medulla-handler-sparql network_design` and `cargo bench -p medulla-plan --bench thresholds -- network/cq_proved`.
