//! Layer: graph-core.
//! medulla-core-exchange: the open exchange formats split from medulla-core. It holds the
//! BPMN 2.0 and DMN reader, graph mapping and exporter (`process_exchange`), the canonical
//! process form with its admission and export (`process_import`, `process_compile`) and the
//! ArchiMate Open Exchange Format reader, graph mapping and writer (`architecture_exchange`).
//! The two exchange families share one XML tree reader and one mutation list, so they move
//! together.
//!
//! Layer below medulla-core, which it split from: medulla-core depends on it and it names
//! nothing in medulla-core. Budget: 15,000 lines of Rust.

// MEDULLA-CQ-ORCH-R702: native BPMN 2.0 read and export.
pub mod process_exchange;
pub mod process_import;
// MEDULLA-CQ-ORCH-R701.2: canonical process form, admission and export.
/// ArchiMate Open Exchange Format reader, graph mapping and writer (MEDULLA-CQ-ORCH-R705).
pub mod architecture_exchange;
pub mod process_compile;
