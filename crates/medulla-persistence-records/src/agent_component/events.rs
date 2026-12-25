//! The outbox events of component revisions (MEDULLA-DECISION-ENGINE-R073.1).
//!
//! An event names the revisions a commit wrote and holds none of them: a revision is a row that
//! never changes, so whoever takes the event reads the rows it needs. A pack of many thousand
//! entries writes one event for every [`MAX_EVENT_REVISIONS`] of them.

use std::collections::BTreeMap;

use medulla_agent_types::agent_component::{
    AgentComponentKind, AgentComponentRevisionRef, MAX_EVENT_REVISIONS,
};
use medulla_mutation_types::mutation_scope::MutationOutboxIntent;
use medulla_types_contract::contract::Digest256;

use super::*;

/// Why the revisions of an event could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventFault {
    /// The event is none of this tenant, or names a revision that is not there.
    Invalid(String),
    /// The library could not be read now.
    Unreadable(String),
}

/// One revision an event names: what happened to it, and the revision itself or why this one can
/// never be read. The others of the event do not depend on it.
pub type EventComponents = Vec<(
    AgentComponentMutationKind,
    Result<AgentComponentEntry, String>,
)>;

/// How an event ends whose revisions are applied one by one: every one is tried, and the event
/// takes the first fault that may pass, else the first one that stays.
#[derive(Debug)]
pub struct Applied<E> {
    passing: Option<E>,
    lasting: Option<E>,
}

impl<E> Default for Applied<E> {
    fn default() -> Self {
        Self {
            passing: None,
            lasting: None,
        }
    }
}

impl<E> Applied<E> {
    /// Take the outcome of one revision; `passes` says whether a fault may pass.
    pub fn note(&mut self, outcome: Result<(), E>, passes: impl FnOnce(&E) -> bool) {
        if let Err(fault) = outcome {
            let held = if passes(&fault) {
                &mut self.passing
            } else {
                &mut self.lasting
            };
            held.get_or_insert(fault);
        }
    }

    pub fn end(self) -> Result<(), E> {
        self.passing.or(self.lasting).map_or(Ok(()), Err)
    }
}

pub(super) fn encode(
    revisions: Vec<AgentComponentRevisionRef>,
    context: &AgentLibraryMutationContext,
) -> Result<Vec<u8>, String> {
    let event = AgentComponentOutboxEvent {
        schema_version: AGENT_COMPONENT_SCHEMA_VERSION,
        tenant_id: context.tenant_id.clone(),
        revisions,
        performing_actor: context.caller_principal.clone(),
        action_actor_scope: context.actor_scope.clone(),
    };
    event.validate()?;
    medulla_storage_recovery::codec::encode_bounded(&event, "agent component outbox event")
}

/// One page of the revisions of a commit: its event, and the digest that binds it to the commit.
pub struct RevisionPage {
    pub intent: MutationOutboxIntent,
    pub digest: String,
}

/// The events of `components`, in their order.
pub fn revision_pages<'a>(
    components: impl ExactSizeIterator<Item = (AgentComponentMutationKind, &'a AgentComponentEntry)>,
    context: &AgentLibraryMutationContext,
) -> Result<Vec<RevisionPage>, String> {
    let mut pages = Vec::with_capacity(components.len().div_ceil(MAX_EVENT_REVISIONS));
    let mut open = Vec::new();
    let last = components.len();
    for (at, (kind, component)) in components.enumerate() {
        open.push(AgentComponentRevisionRef::of(kind, component)?);
        if open.len() == MAX_EVENT_REVISIONS || at + 1 == last {
            pages.push(revision_page(std::mem::take(&mut open), context)?);
        }
    }
    Ok(pages)
}

fn revision_page(
    revisions: Vec<AgentComponentRevisionRef>,
    context: &AgentLibraryMutationContext,
) -> Result<RevisionPage, String> {
    let tenant_id = &context.tenant_id;
    let first = &revisions[0];
    let key = format!(
        "{tenant_id}:{}:{}",
        first.component_id, first.entry_revision
    );
    let headers = BTreeMap::from([
        (
            "schema_version".to_string(),
            AGENT_COMPONENT_SCHEMA_VERSION.to_string(),
        ),
        ("tenant_id".to_string(), tenant_id.clone()),
        ("revisions".to_string(), revisions.len().to_string()),
    ]);
    let payload = encode(revisions, context)?;
    let digest = Digest256::framed(b"medulla/agent-component-page/v1", &[&payload])?.to_hex();
    Ok(RevisionPage {
        intent: MutationOutboxIntent {
            topic: AGENT_COMPONENT_OUTBOX_TOPIC.to_string(),
            key,
            payload,
            headers,
        },
        digest,
    })
}

impl AgentLibraryStore {
    /// The event in `payload` and those of its revisions whose kind is `wanted`. All of them are
    /// read from one state of the library.
    pub fn components_of_event(
        &self,
        tenant_id: &str,
        payload: &[u8],
        wanted: impl Fn(AgentComponentKind) -> bool,
    ) -> Result<(AgentComponentOutboxEvent, EventComponents), EventFault> {
        let invalid = |error: String| EventFault::Invalid(error);
        let event: AgentComponentOutboxEvent =
            medulla_storage_recovery::codec::decode_ledger_record(payload)
                .map_err(|error| invalid(error.to_string()))?;
        event.validate().map_err(invalid)?;
        if event.tenant_id != tenant_id {
            return Err(EventFault::Invalid(
                "the component event names another tenant than its outbox".to_string(),
            ));
        }
        let mut found = Vec::new();
        if !event.revisions.iter().any(|one| wanted(one.kind)) {
            return Ok((event, found));
        }
        let read = self.read().map_err(EventFault::Unreadable)?;
        let rows = read
            .open_owner_table(medulla_storage::AGENT_COMPONENT_REVISIONS)
            .map_err(EventFault::Unreadable)?;
        for one in event.revisions.iter().filter(|one| wanted(one.kind)) {
            let key = (tenant_id, one.component_id.as_str(), one.entry_revision);
            let row = rows
                .get(key)
                .map_err(|error| EventFault::Unreadable(error.to_string()))?;
            let named = match row {
                Some(row) => named_revision(one, tenant_id, row.value()),
                None => Err(format!(
                    "COMPONENT_REVISION_GONE: revision {} of '{}' is not there",
                    one.entry_revision, one.component_id
                )),
            };
            found.push((one.change, named));
        }
        Ok((event, found))
    }
}

#[cfg(any(test, feature = "test-support"))]
impl AgentLibraryStore {
    /// Commit one event of `caller` that names `revisions`, which the library need not hold.
    pub fn emit_component_event_for_test(
        &self,
        tenant_id: &str,
        caller: &str,
        nonce: u8,
        revisions: Vec<AgentComponentRevisionRef>,
    ) {
        use crate::connector_pack_rows::admitted::{PackWriteEffects, PackWriteIdentity};
        const PURPOSE: &str = "agent-component:test-event";
        let key = format!("test-event:{nonce}");
        let mut context = super::super::agent_fixtures::mutation_context(
            self, tenant_id, &key, nonce, 0, PURPOSE,
        );
        context.caller_principal = caller.to_string();
        let page = revision_page(revisions, &context).expect("the event is well formed");
        let identity = PackWriteIdentity {
            purpose: PURPOSE,
            kind: "agent-component-test-event",
            slug: "agent-component",
            subject: &key,
            revision: 0,
            discriminator: None,
            result_schema: AGENT_COMPONENT_RESULT_SCHEMA_ID,
            noun: "agent component event",
        };
        let effects = PackWriteEffects {
            operations: crate::agent_revision::lifecycle_operations(
                "agent_component_page".to_string(),
                page.digest,
            ),
            outbox: vec![page.intent],
        };
        self.commit_pack_write::<String>(&context, identity, effects, |_, staged| {
            Ok(staged.batch_id.clone())
        })
        .expect("the event commits");
    }
}

/// The stored revision `bytes`, when it is the one `named` says.
fn named_revision(
    named: &AgentComponentRevisionRef,
    tenant_id: &str,
    bytes: &[u8],
) -> Result<AgentComponentEntry, String> {
    let id = named.component_id.as_str();
    let entry = decode_revision::<ComponentLayer>(bytes)?;
    require_physical_key::<ComponentLayer>(&entry, tenant_id, id, named.entry_revision)?;
    if entry.kind != named.kind || entry.definition_digest != named.definition_digest {
        return Err(format!(
            "COMPONENT_REVISION_DIFFERS: revision {} of '{id}' is not the one the event names",
            named.entry_revision
        ));
    }
    Ok(entry)
}

#[cfg(test)]
mod tests {
    use super::super::super::agent_fixtures::{mutation_context, open_agent_store};
    use super::*;

    // spec: MEDULLA-DECISION-ENGINE-R073.1
    #[test]
    fn a_page_names_256_revisions_and_the_next_event_the_rest() {
        let (_dir, store) = open_agent_store();
        let context = mutation_context(&store, "tenant-a", "page", 1, 0, "agent-component:publish");
        let entries: Vec<_> = (0..MAX_EVENT_REVISIONS + 1)
            .map(|at| {
                let draft = test_component_draft("tenant-a", &format!("tool:{at:04}"));
                AgentComponentEntry::publish(draft, 1, 10).unwrap()
            })
            .collect();
        let published = AgentComponentMutationKind::Publish;
        let pages = revision_pages(entries.iter().map(|one| (published, one)), &context).unwrap();
        let named: Vec<Vec<String>> = pages
            .iter()
            .map(|page| {
                let event: AgentComponentOutboxEvent =
                    medulla_storage_recovery::codec::decode_ledger_record(&page.intent.payload)
                        .unwrap();
                event.validate().unwrap();
                event
                    .revisions
                    .into_iter()
                    .map(|one| one.component_id)
                    .collect()
            })
            .collect();
        assert_eq!(
            named.iter().map(Vec::len).collect::<Vec<_>>(),
            [MAX_EVENT_REVISIONS, 1]
        );
        assert!(named
            .concat()
            .iter()
            .eq(entries.iter().map(|one| &one.component_id)));
        assert_ne!(pages[0].digest, pages[1].digest);

        let payload = &pages[0].intent.payload;
        let foreign = store.components_of_event("tenant-b", payload, |_| true);
        assert!(matches!(foreign, Err(EventFault::Invalid(_))));
        let (_, missing) = store
            .components_of_event("tenant-a", payload, |_| true)
            .unwrap();
        assert_eq!(missing.len(), MAX_EVENT_REVISIONS);
        assert!(missing.iter().all(|(_, one)| one
            .as_ref()
            .is_err_and(|error| error.starts_with("COMPONENT_REVISION_GONE"))));
        // A consumer that wants none of the kinds reads no row at all.
        let (_, none) = store
            .components_of_event("tenant-a", payload, |_| false)
            .unwrap();
        assert!(none.is_empty());
        let retired = AgentComponentMutationKind::Retire;
        assert!(revision_pages([(retired, &entries[0])].into_iter(), &context).is_err());
    }

    /// What a pack adds to its commit beside its rows grows by a page, not by a component, and
    /// stays far below what one batch may hold.
    // spec: MEDULLA-DECISION-ENGINE-R073.1
    #[test]
    fn a_pack_of_100_000_components_writes_391_events() {
        use medulla_mutation_types::mutation_scope::{
            MAX_MUTATION_OUTBOX_HEADERS, MAX_MUTATION_WRITE_BYTES,
        };
        let (_dir, store) = open_agent_store();
        let context = mutation_context(&store, "tenant-a", "page", 1, 0, "agent-component:publish");
        let draft = test_component_draft("tenant-a", "mcp:large-pack/tool/operation");
        let entry = AgentComponentEntry::publish(draft, 1, 10).unwrap();
        for (components, events) in [(25_000, 98), (100_000, 391)] {
            let named = vec![(AgentComponentMutationKind::Publish, &entry); components];
            let pages = revision_pages(named.into_iter(), &context).unwrap();
            assert_eq!(pages.len(), events);
            let headers: usize = pages.iter().map(|page| page.intent.headers.len()).sum();
            let bytes: usize = pages.iter().map(|page| page.intent.payload.len()).sum();
            assert!(headers < MAX_MUTATION_OUTBOX_HEADERS / 50, "{headers}");
            assert!(bytes < MAX_MUTATION_WRITE_BYTES / 2, "{bytes}");
            println!("{components} components: {events} events, {headers} headers, {bytes} bytes");
        }
    }

    #[test]
    fn a_fault_that_may_pass_decides_before_one_that_stays() {
        let passes = |fault: &&str| fault.starts_with("later");
        let mut applied = Applied::default();
        for outcome in [Ok(()), Err("never"), Err("later 1"), Ok(()), Err("later 2")] {
            applied.note(outcome, passes);
        }
        assert_eq!(applied.end(), Err("later 1"));
        let mut applied = Applied::default();
        applied.note(Err("never"), passes);
        assert_eq!(applied.end(), Err("never"));
        assert_eq!(Applied::<&str>::default().end(), Ok(()));
    }
}
