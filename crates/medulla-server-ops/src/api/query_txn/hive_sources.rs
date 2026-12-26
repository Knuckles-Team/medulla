//! The caller-scoped metastore sources of one `hive()` query
//! (MEDULLA-UNIFIED-DATA-PLANE-R038.4.3).
//!
//! [`OwnedHiveSources`] is built from [`ForeignSourceCatalog::registry_for`], so it holds exactly
//! the metastore sources the verified caller owns (or holds an exact share grant for). A name
//! another tenant registered is not in the list and resolves to the same refusal as a name nobody
//! registered. A location the catalog names is read only under `foreign.metastore.allowed_roots`.
//! Scan limits and the connect timeout are the resolved `metastore.*` knob values.

use std::sync::Arc;
use std::time::Duration;

use medulla_attached_source_types::allowed_files::FOREIGN_METASTORE_ALLOWED_ROOTS;
use medulla_federation_foreign_sources::federation_ssrf::{
    check_metastore_endpoint, OutboundAllow,
};
use medulla_lake::metastore::orc::LocalFileBytes;
use medulla_lake::metastore::scan::ScanLimits;
use medulla_lake::metastore::thrift::HmsClient;
use medulla_lake::metastore::{MetastoreCatalogSpec, MetastoreError};
use medulla_query_types::wire::ForeignSourceSpec;
use medulla_server_request_context::knob_config::allowed_roots;
use medulla_sql::sql::metastore_federation::{HiveSource, HiveSources};

/// The metastore client of one registered source, timeout from `metastore.timeout_ms`. The
/// spec and its endpoint are judged here, before any connection of a registration, a discovery or
/// a query, and the client dials only the addresses the gate admitted.
pub fn hms_client(
    label: &str,
    spec: &MetastoreCatalogSpec,
    allow: &OutboundAllow,
) -> Result<HmsClient, MetastoreError> {
    spec.validate()?;
    let addresses =
        check_metastore_endpoint(&spec.endpoint, allow).map_err(MetastoreError::SpecInvalid)?;
    let timeout_ms = medulla_server_request_context::knob_config::knobs().metastore_timeout_ms;
    Ok(HmsClient::new(
        addresses,
        label,
        spec.database_filter.clone(),
        Duration::from_millis(timeout_ms),
        allowed_roots(FOREIGN_METASTORE_ALLOWED_ROOTS).to_vec(),
    ))
}

/// The metastore sources one caller may name, by registered name.
pub struct OwnedHiveSources {
    sources: Vec<(String, MetastoreCatalogSpec)>,
    allow: OutboundAllow,
}

impl OwnedHiveSources {
    /// Keeps the `Metastore` entries of `registry` names with their specs; `allow` is the
    /// server's outbound allow-list.
    pub fn from_specs<'a>(
        specs: impl IntoIterator<Item = (&'a str, &'a ForeignSourceSpec)>,
        allow: OutboundAllow,
    ) -> Self {
        let mut sources: Vec<_> = specs
            .into_iter()
            .filter_map(|(name, spec)| match spec {
                ForeignSourceSpec::Metastore {
                    endpoint,
                    database_filter,
                    auth_ref,
                } => Some((
                    name.to_string(),
                    MetastoreCatalogSpec {
                        endpoint: endpoint.clone(),
                        database_filter: database_filter.clone(),
                        auth_ref: auth_ref.clone(),
                    },
                )),
                _ => None,
            })
            .collect();
        sources.sort_by(|a, b| a.0.cmp(&b.0));
        Self { sources, allow }
    }
}

impl HiveSources for OwnedHiveSources {
    fn resolve(&self, source: Option<&str>) -> Result<HiveSource, MetastoreError> {
        let (name, spec) = match (source, self.sources.as_slice()) {
            (Some(name), all) => all.iter().find(|(n, _)| n == name).ok_or_else(|| {
                MetastoreError::SpecInvalid(format!("metastore source {name} is not registered"))
            })?,
            (None, [only]) => only,
            (None, []) => {
                return Err(MetastoreError::SpecInvalid(
                    "no metastore source is registered".into(),
                ))
            }
            (None, _) => return Err(MetastoreError::SpecInvalid(
                "several metastore sources are registered; name one: hive('source', 'db.table')"
                    .into(),
            )),
        };
        let knobs = medulla_server_request_context::knob_config::knobs();
        Ok(HiveSource {
            label: name.clone(),
            client: Arc::new(hms_client(name, spec, &self.allow)?),
            bytes: Arc::new(LocalFileBytes {
                source_label: name.clone(),
                allowed_roots: allowed_roots(FOREIGN_METASTORE_ALLOWED_ROOTS).to_vec(),
            }),
            limits: ScanLimits::new(
                knobs.metastore_list_page_size,
                knobs.metastore_max_partitions,
            ),
        })
    }
}
