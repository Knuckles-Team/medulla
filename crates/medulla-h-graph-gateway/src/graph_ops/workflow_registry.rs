//! Served workflow registry writes (MEDULLA-DECISION-ENGINE-R166.3, R166.4).
//!
//! `WorkflowRegistry::Register` is gateway-routed (`Route::WorkflowRegistry`): the
//! registration commits as the one `:WorkflowRegistration` node write through the staged
//! gateway. A refused register writes nothing. Registering the stored record
//! again is a no-op that returns it; a different lifecycle state is an update of
//! the same node, and other content needs a new version (MEDULLA-DECISION-ENGINE-R166.10).
//! A person registers for itself or, with the right to, for the tenant; a registration of
//! another person is one that does not exist. `Read` is a graph read served by the catalog admin route in
//! `medulla-h-admin` and never reaches this module.

use super::*;
use medulla_decision_program_types::decision::task_plan::workflow::check_startable;
use medulla_protocol_types_result_contract::result_contract::coordination::WorkflowRegistryRegister;
use medulla_work_types_orchestration::orchestration::workflow_machine::WORKFLOW_MACHINE;
use medulla_work_types_orchestration::orchestration::workflows::{
    WorkflowHolder, WorkflowIdentity, WorkflowLifecycle, WorkflowOwner, WorkflowRegistrationEntry,
    WorkflowRegistryError, WorkflowRegistryOp,
};

/// The closed refusal codes of the workflow registry; each is a registered
/// `ServerErrorCode`. Only the registration test reads the closed list.
#[cfg(test)]
pub const REFUSALS: &[&str] = &[
    "WORKFLOW_ID_MISSING",
    "WORKFLOW_VERSION_MISSING",
    "WORKFLOW_DIGEST_INVALID",
    "WORKFLOW_IDENTITY_UNKNOWN",
    "WORKFLOW_UNAUTHORIZED",
];

fn refuse(error: WorkflowRegistryError, detail: impl std::fmt::Display) -> String {
    format!("{}: {detail}", error.code())
}

/// What an admitted `Register` does.
#[derive(Debug)]
pub enum Admitted {
    /// The same record is already stored: return it, commit nothing.
    Same(WorkflowRegistrationEntry),
    /// Commit this write of the node, then return the entry. The method is boxed so
    /// the enum stays the size of the small variant.
    Write(Box<Method>, WorkflowRegistrationEntry),
}

/// Who registers: the verified caller, and whether it writes the registrations of the tenant.
#[derive(Clone, Copy)]
pub struct Registrar<'a> {
    pub tenant_id: &'a str,
    pub tenant_scope: &'a str,
    /// `None` where no caller is named: everything is of the tenant.
    pub person: Option<&'a str>,
    /// The process, whose registrations are of the tenant when it does not say otherwise.
    pub process: bool,
    pub for_the_tenant: bool,
}

impl<'a> Registrar<'a> {
    fn of(ctx: &MutationCtx<'a>, tenant_id: &'a str) -> Self {
        let person = ctx.caller.filter(|caller| !caller.is_empty());
        let process = person.is_none_or(|caller| ctx.isolation.is_system(caller));
        let administers = ctx
            .read_authority
            .and_then(|authority| authority.carrier())
            .is_some_and(|carrier| carrier.is_admin());
        Self {
            tenant_id,
            tenant_scope: ctx.tenant_scope,
            person,
            process,
            for_the_tenant: process || administers,
        }
    }

    /// Whose the registration will be. The refusals say nothing about what is stored.
    fn holder(&self, asked: Option<WorkflowOwner>) -> Result<WorkflowHolder<'a>, String> {
        let owner = match asked {
            _ if self.person.is_none() => WorkflowOwner::Tenant,
            None if self.process => WorkflowOwner::Tenant,
            asked => asked.unwrap_or(WorkflowOwner::Mine),
        };
        let refused = |detail: &str| Err(refuse(WorkflowRegistryError::Unauthorized, detail));
        let person = match owner {
            WorkflowOwner::Mine => self.person,
            WorkflowOwner::Tenant if self.for_the_tenant => None,
            WorkflowOwner::Tenant => {
                return refused("the process or an administrator registers for the tenant")
            }
            WorkflowOwner::Shared => {
                return refused("a workflow of another person can be read and started, not changed")
            }
        };
        Ok(WorkflowHolder {
            tenant_scope: self.tenant_scope,
            person,
        })
    }
}

/// Admit one registration against the stored node, writing nothing.
pub fn admit_registration(
    core: &GraphCore,
    registrar: Registrar<'_>,
    registration: &WorkflowRegistrationEntry,
) -> Result<Admitted, String> {
    let tenant_scope = registrar.tenant_scope;
    let identity = &registration.identity;
    registration.validate_steps()?;
    registration.validate_skills()?;
    registration.validate_texts()?;
    check_startable(registration)?;
    identity
        .validate_names()
        .map_err(|error| refuse(error, "invalid workflow identity"))?;
    let content_digest = registration.digest_of_content();
    if !identity.content_digest.is_empty() && identity.content_digest != content_digest {
        return Err(refuse(
            WorkflowRegistryError::ContentDigestInvalid,
            format!("the digest of this content is {content_digest}; leave it out or send it"),
        ));
    }
    if !registration.owner_scope.is_empty() && registration.owner_scope != tenant_scope {
        return Err(refuse(
            WorkflowRegistryError::Unauthorized,
            "owner_scope must be the verified tenant scope",
        ));
    }
    let holder = registrar.holder(registration.owner)?;
    let owner_ref = holder.reference();
    if registration
        .owner_ref
        .as_ref()
        .is_some_and(|sent| *sent != owner_ref)
    {
        return Err(refuse(
            WorkflowRegistryError::Unauthorized,
            "owner_ref must name the one who registers",
        ));
    }
    let entry = WorkflowRegistrationEntry {
        identity: WorkflowIdentity {
            content_digest,
            ..identity.clone()
        },
        owner_scope: tenant_scope.to_string(),
        owner: Some(match holder.person {
            Some(_) => WorkflowOwner::Mine,
            None => WorkflowOwner::Tenant,
        }),
        owner_ref: Some(owner_ref),
        lifecycle: registration.lifecycle,
        summary: registration.summary.clone(),
        questions: registration.questions.clone(),
        steps: registration.steps.clone(),
        steps_digest: registration.digest_of_steps(),
        skills: registration.skills.clone(),
    };
    let node_id = entry.node_id();
    let stored = core.get_node_properties(&node_id).and_then(|blob| {
        medulla_graph_core::unreadable::decoded(
            &node_id,
            medulla_types::msgpack::decode_property_object(&blob),
        )
    });
    let before = match stored
        .as_ref()
        .and_then(|row| WorkflowRegistrationEntry::from_node_properties(row, holder.person))
    {
        Some(stored) => {
            if stored.identity != entry.identity {
                return Err(refuse(
                    WorkflowRegistryError::ContentDigestInvalid,
                    format!(
                        "this version is stored with the content {}; other content needs a new \
                         version",
                        stored.identity.content_digest
                    ),
                ));
            }
            if stored.lifecycle == entry.lifecycle {
                return Ok(Admitted::Same(stored));
            }
            // MEDULLA-ORCH-VOCAB-R815.9: a changed lifecycle fires the event of the
            // requested state on the stored one; `Reactivate` has no edge.
            stored
                .lifecycle
                .apply(WorkflowLifecycle::event_to(entry.lifecycle))
                .map_err(|refused| refused.to_string())?;
            Some(stored.lifecycle)
        }
        None if stored.is_some() => {
            return Err(format!("INVALID_ARGUMENT: {node_id} is no registration"));
        }
        None if entry.lifecycle != WORKFLOW_MACHINE.initial => {
            return Err("INVALID_ARGUMENT: a first registration is active".to_string());
        }
        None => None,
    };
    let encoded = |row: &serde_json::Value| {
        rmp_serde::to_vec_named(row)
            .map_err(|error| format!("INVALID_ARGUMENT: workflow encoding failed: {error}"))
    };
    // Another registration of this version between the read and the commit loses nothing: the
    // create finds its node, and the move finds another state.
    let write = match before {
        None => Method::CreateNodeIfAbsent {
            node_id,
            properties_msgpack: encoded(&entry.node_properties(registrar.tenant_id, holder))?,
        },
        Some(before) => Method::CompareAndSetNodeFields {
            node_id,
            conditions_msgpack: encoded(&serde_json::json!({
                "content_digest": entry.identity.content_digest,
                "lifecycle": before.as_str(),
            }))?,
            updates_msgpack: encoded(&serde_json::json!({
                "lifecycle": entry.lifecycle.as_str(),
            }))?,
        },
    };
    Ok(Admitted::Write(Box::new(write), entry))
}

/// The `Route::WorkflowRegistry` entry: admit the registration, then commit it.
pub async fn handle_workflow_register(
    ctx: &MutationCtx<'_>,
    tenant_id: &str,
    method: &Method,
) -> Option<Response> {
    let Method::WorkflowRegistry { op } = method else {
        return None;
    };
    let WorkflowRegistryOp::Register { registration } = op.as_ref() else {
        return Some(Response::err(
            ctx.req_id,
            "INVALID_ARGUMENT: a WorkflowRegistry read is served by the catalog admin route",
        ));
    };
    let (write, entry) =
        match admit_registration(ctx.core, Registrar::of(ctx, tenant_id), registration) {
            Ok(Admitted::Same(entry)) => {
                return Some(Response::ok(
                    ctx.req_id,
                    ResultPayload::of::<WorkflowRegistryRegister>(entry),
                ));
            }
            Ok(Admitted::Write(write, entry)) => (*write, entry),
            Err(error) => return Some(Response::err(ctx.req_id, error)),
        };
    let ctx = &MutationCtx {
        status_writer: medulla_types::edit_machine::StatusWriter::TenantRecords,
        ..*ctx
    };
    let plan = MutationPlan::for_method(&write);
    let owned = write.clone();
    Some(
        medulla_server_ops::api::ingest::graph::commit_gateway(ctx, &plan, &write, move |core| {
            use medulla_h_graph_ops::graph_ops::policy_source::apply_node_write;
            if !apply_node_write(core, &owned)? {
                return Err(
                    "WRITE_CONFLICT: this version was registered or moved at the same time; read \
                     it again"
                        .to_string(),
                );
            }
            ResultPayload::of::<WorkflowRegistryRegister>(entry)
        })
        .await,
    )
}
