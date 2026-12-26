//! Layer: handlers.
//! medulla-handler-admin-pack-validation: The checks a connector pack passes before it is admitted.
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

/// / Moved from the facade (MEDULLA-CONTRACT-R056).
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod connector_pack_projection;
/// The module `retired_terms`.
pub mod retired_terms;
/// Holds the modules of `admin`.
pub mod admin {
    /// Holds the modules of `admin::connector_pack`.
    pub mod connector_pack {
        /// The module `admin::connector_pack::admitted`.
        #[cfg(feature = "rdf")]
        #[allow(missing_docs)]
        pub mod admitted;
        /// The module `admin::connector_pack::surface_vocab`.
        #[cfg(feature = "rdf")]
        #[allow(missing_docs)] // docs pending: reached across the crate split
        pub mod surface_vocab;
        /// Holds the modules of `admin::connector_pack::import`.
        #[cfg(all(feature = "redb", feature = "blob"))]
        pub mod import {
            /// The module `admin::connector_pack::import::annotations`.
            #[allow(missing_docs)] // docs pending: reached across the crate split
            pub mod annotations;
            /// The module `admin::connector_pack::import::catalog_attributes`.
            #[allow(missing_docs)] // docs pending: reached across the crate split
            pub mod catalog_attributes;
            /// The module `admin::connector_pack::import::contract_rdf`.
            #[cfg(feature = "rdf")]
            #[allow(missing_docs)] // docs pending: reached across the crate split
            pub mod contract_rdf;
            /// The module `admin::connector_pack::import::facts`.
            #[allow(missing_docs)] // docs pending: reached across the crate split
            pub mod facts;
            /// The module `admin::connector_pack::import::front_matter`.
            #[allow(missing_docs)] // docs pending: reached across the crate split
            pub mod front_matter;
            /// The module `admin::connector_pack::import::json`.
            #[allow(missing_docs)] // docs pending: reached across the crate split
            pub mod json;
            /// The module `admin::connector_pack::import::nutrition`.
            #[cfg(feature = "rdf")]
            #[allow(missing_docs)]
            pub mod nutrition;
            /// The module `admin::connector_pack::import::skill_files`.
            #[allow(missing_docs)]
            pub mod skill_files;
            /// The module `admin::connector_pack::import::validation`.
            #[allow(missing_docs)] // docs pending: reached across the crate split
            pub mod validation;
        }
    }
}
