//! The right of a verified caller to write a foreign source into a query
//! (MEDULLA-UNIFIED-DATA-PLANE-R942): the one that registers a source.
//!
//! Every way that runs a plan resolves its registry for the caller here or through
//! `served_foreign_leg`, and every way that stores a plan asks [`admit_plan`] first. The executor
//! reads a source written out in full only under a registry that carries the caller's grant, so a
//! way that asks nobody reads none.

use medulla_federation_engine::federation::ForeignSourceRegistry;
use medulla_federation_engine::inline_source::{refusal, InlineSourceGrant};
use medulla_query_types::wire::{has_inline_source, Op};
use medulla_server_api_knob_config::carrier::CarrierAuthority;

/// The grant of `caller`, or `None` for a caller who may not register a source and for a request
/// that carries no verified tenant authority.
pub fn grant_of(caller: Option<&CarrierAuthority>) -> Option<InlineSourceGrant> {
    let caller = caller?;
    if caller.is_admin() {
        return Some(InlineSourceGrant::for_administrator(caller.agent_id()));
    }
    InlineSourceGrant::for_scopes(caller.agent_id(), caller.scopes())
}

/// Require the right when `written` says that the request writes a source out in full, and
/// answer the grant to run it under.
pub fn require(
    caller: Option<&CarrierAuthority>,
    written: bool,
) -> Result<Option<InlineSourceGrant>, String> {
    if !written {
        return Ok(None);
    }
    grant_of(caller).map(Some).ok_or_else(refusal)
}

/// Admit `ops` for `caller`, before anything is connected to, opened, stored or answered from a
/// cache.
pub fn admit_plan(
    caller: Option<&CarrierAuthority>,
    ops: &[Op],
) -> Result<Option<InlineSourceGrant>, String> {
    require(caller, has_inline_source(ops))
}

/// The registry of a plan that reads no registered source: empty, with the caller's grant, or
/// `None` when the plan writes no source out in full.
pub fn registry_for_plan(
    caller: Option<&CarrierAuthority>,
    ops: &[Op],
) -> Result<Option<ForeignSourceRegistry>, String> {
    Ok(admit_plan(caller, ops)?.map(|grant| {
        // The addresses the operator allows count here as for every other plan.
        let allow = medulla_federation_engine::federation_ssrf::OutboundAllow::from_entries(
            medulla_server_api::state::federation_allow_from_env(),
        );
        let allow = match caller {
            Some(caller) => allow.for_tenant(caller.tenant_scope()),
            None => allow,
        };
        let mut registry = ForeignSourceRegistry::with_allow(allow);
        registry.grant_inline_sources(grant);
        registry
    }))
}
