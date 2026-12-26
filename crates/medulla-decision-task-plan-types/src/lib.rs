//! Layer: contract.
//! medulla-decision-task-plan-types: The task plan of a decision: steps, branches, critical path, horizon and trajectory.
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

/// Holds the modules of `decision`.
pub mod decision {
    /// The module `decision::task_plan`.
    #[allow(missing_docs)] // docs pending: reached across the crate split
    pub mod task_plan;
    /// Holds the modules of `decision::knob_families`.
    pub mod knob_families {
        /// The module `decision::knob_families::fanout`.
        #[allow(missing_docs)]
        pub mod fanout;
    }
    /// Holds the modules of `decision::statistical`.
    pub mod statistical {
        /// The module `decision::statistical::body`.
        #[allow(missing_docs)]
        pub mod body;
        /// The module `decision::statistical::features`.
        #[allow(missing_docs)] // docs pending: reached across the crate split
        pub mod features;
    }
}
