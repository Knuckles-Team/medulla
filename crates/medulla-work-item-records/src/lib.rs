//! Layer: engine.
//! medulla-work-item-records: The records of a work item: state, checkpoint, effect, plan and capability.
//! Budget: 15,000 lines of Rust.

#![recursion_limit = "256"]
#![forbid(unsafe_code)]
#![deny(missing_docs)]

/// Holds the modules of `redb_store`.
pub mod redb_store {
    /// The module `redb_store::graph_row_tables`.
    #[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
    pub mod graph_row_tables;
    /// The module `redb_store::work_item_capability`.
    #[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
    pub mod work_item_capability;
    /// Holds the modules of `redb_store::work_item`.
    pub mod work_item {
        /// The module `redb_store::work_item::checkpoint`.
        #[allow(missing_docs)]
        pub mod checkpoint;
        /// The module `redb_store::work_item::current_plan`.
        #[allow(missing_docs)]
        pub mod current_plan;
        /// The module `redb_store::work_item::effect`.
        #[allow(missing_docs)]
        pub mod effect;
        /// The module `redb_store::work_item::machine`.
        #[allow(missing_docs)]
        pub mod machine;
        /// The module `redb_store::work_item::read`.
        #[allow(missing_docs)]
        pub mod read;
        /// The module `redb_store::work_item::run_owner`.
        #[allow(missing_docs)]
        pub mod run_owner;
        /// The module `redb_store::work_item::trace_critique`.
        #[allow(missing_docs)]
        pub mod trace_critique;
    }
}
