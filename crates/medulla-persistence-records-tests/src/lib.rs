//! Layer: tests.
//! medulla-persistence-records-tests: Tests of the agent library and its templates over a real store.
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

/// Holds the modules of `agent_library`.
#[cfg(feature = "redb")]
pub mod agent_library {
    /// The module `agent_library::tests`.
    #[cfg(test)]
    #[allow(missing_docs)]
    pub mod tests;
    /// Holds the modules of `agent_library::offered`.
    pub mod offered {
        /// The module `agent_library::offered::tests`.
        #[cfg(test)]
        #[allow(missing_docs)]
        pub mod tests;
    }
}
/// Holds the modules of `agent_template`.
#[cfg(feature = "redb")]
pub mod agent_template {
    /// The module `agent_template::tests`.
    #[cfg(test)]
    #[allow(missing_docs)]
    pub mod tests;
}
