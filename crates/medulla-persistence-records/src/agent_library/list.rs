//! Bounded, cursor-paged listing of one tenant's Agent Library heads
//! (MEDULLA-TYPED-PACKS-R011.1).

use medulla_agent_types::agent_library::list::{
    decode_list_cursor, encode_list_cursor, list_page_limit, validate_list_request,
};
use medulla_agent_types::agent_library::{
    AgentLibraryLifecycle, AgentLibraryListEntry, AgentLibraryPage,
};

use super::framing::NewWork;
use super::*;

/// Most stored bytes of the agents of one page. The first agent always fits.
const MAX_AGENT_LIBRARY_LIST_BYTES: usize = 8 * 1024 * 1024;

impl AgentLibraryStore {
    /// One page of the tenant's agents, in agent id order, each as its head revision.
    ///
    /// A page is filled up to the caller's `limit` or the byte bound, or it is the last one. It
    /// carries a cursor exactly when more agents of the listing follow
    /// (MEDULLA-DURABLE-KERNEL-R028.11). The tenant half of every key is the request's, so no cursor can
    /// walk out of the tenant prefix. A published agent that takes no new work says why; the
    /// reason says what its template asks for today when `names_limits`.
    pub fn list(
        &self,
        tenant_id: &str,
        lifecycle: Option<AgentLibraryLifecycle>,
        limit: Option<u32>,
        cursor: Option<&str>,
        names_limits: bool,
    ) -> Result<AgentLibraryPage, String> {
        validate_list_request(tenant_id, limit, cursor)?;
        let resume_after = cursor
            .map(|cursor| decode_list_cursor(tenant_id, cursor))
            .transpose()?;
        scan_list_page(
            &NewWork::new(self, tenant_id, names_limits)?,
            tenant_id,
            lifecycle,
            list_page_limit(limit),
            resume_after.as_deref(),
        )
    }
}

fn scan_list_page(
    work: &NewWork<'_>,
    tenant_id: &str,
    lifecycle: Option<AgentLibraryLifecycle>,
    limit: usize,
    resume_after: Option<&str>,
) -> Result<AgentLibraryPage, String> {
    let read = work.rows();
    let heads = read.open_owner_table(medulla_storage::AGENT_LIBRARY_HEADS)?;
    let revisions = read.open_owner_table(medulla_storage::AGENT_LIBRARY_REVISIONS)?;
    let mut entries = Vec::new();
    let mut bytes = 0usize;
    // The last agent this page shows.
    let mut last_shown: Option<String> = None;
    let mut truncated = false;
    let start = resume_after.unwrap_or("");
    for row in heads
        .range((tenant_id, start)..)
        .map_err(|error| error.to_string())?
    {
        let (key, head_revision) = row.map_err(|error| error.to_string())?;
        let (row_tenant, agent_id) = key.value();
        if row_tenant != tenant_id {
            break;
        }
        // The cursor is EXCLUSIVE; the range start is inclusive.
        if resume_after == Some(agent_id) {
            continue;
        }
        let head_revision = head_revision.value();
        let value = revisions
            .get((tenant_id, agent_id, head_revision))
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "agent library head points to a missing revision".to_string())?;
        let entry = decode_entry(value.value())?;
        validate_entry_key(&entry, tenant_id, agent_id, head_revision)?;
        if lifecycle.is_some_and(|wanted| entry.lifecycle != wanted) {
            continue;
        }
        if entries.len() >= limit || (!entries.is_empty() && bytes >= MAX_AGENT_LIBRARY_LIST_BYTES)
        {
            truncated = true;
            break;
        }
        bytes = bytes.saturating_add(value.value().len());
        let mut listed = AgentLibraryListEntry::from(&entry);
        if !entry.is_retired() {
            listed.takes_no_new_work = work.stop_of(&entry)?;
        }
        entries.push(listed);
        last_shown = Some(agent_id.to_string());
    }
    let next_cursor = match (truncated, last_shown) {
        (true, Some(agent_id)) => Some(encode_list_cursor(tenant_id, &agent_id)),
        _ => None,
    };
    Ok(AgentLibraryPage {
        entries,
        next_cursor,
    })
}

#[cfg(test)]
mod tests {
    use super::super::{seed_agent_draft_for_test, seed_agent_for_test};
    use super::*;

    fn context(
        store: &AgentLibraryStore,
        number: u32,
        key: &str,
        expected_revision: u64,
    ) -> AgentLibraryMutationContext {
        let mut nonce = [0xAB_u8; 32];
        nonce[..4].copy_from_slice(&number.to_be_bytes());
        AgentLibraryMutationContext {
            request_id: 200_000 + u64::from(number),
            principal: store.owner_principal().to_string(),
            caller_principal: format!("principal:sha256:{}", "a".repeat(64)),
            attempt_nonce: medulla_method_contract::contract::Nonce::from_bytes(nonce),
            tenant_id: "tenant-a".to_string(),
            actor_scope: "action-scope:agent-seed".to_string(),
            purpose_id: "agent-library:publish".to_string(),
            policy_revision: "policy-v1".to_string(),
            policy_digest: current_agent_library_policy_digest().unwrap(),
            policy_decision_id: "agent-library:decision:policy-v1".to_string(),
            idempotency_key: format!("listed:{key}"),
            expected_revision: Some(expected_revision),
            trace_id: None,
            created_at_ms: 5,
        }
    }

    // spec: MEDULLA-DURABLE-KERNEL-R028.11
    /// One retired agent behind more published ones than a page used to look at.
    #[test]
    fn a_filter_that_matches_the_last_agent_finds_it_on_the_first_page() {
        const PUBLISHED: u32 = 4_100;
        let dir = tempfile::tempdir().unwrap();
        let store = AgentLibraryStore::open(&dir.path().to_string_lossy()).unwrap();
        seed_agent_for_test(&store, "tenant-a", "agent-0", 1);
        let first = store.current("tenant-a", "agent-0").unwrap().unwrap();
        let publish = |number: u32, agent_id: String| {
            let mut entry = seed_agent_draft_for_test("tenant-a", &agent_id, 1);
            entry.system_prompt = first.system_prompt.clone();
            entry.tools = first.tools.clone();
            entry.skills = first.skills.clone();
            entry.model_profile = first.model_profile.clone();
            entry.ontologies = first.ontologies.clone();
            let context = context(&store, number, &agent_id, 0);
            store
                .publish(AgentLibraryPublishRequest { context, entry })
                .unwrap();
        };
        for number in 1..PUBLISHED {
            publish(number, format!("agent-{number}"));
        }
        publish(PUBLISHED, "z-retired".into());
        store
            .retire(AgentLibraryRetireRequest {
                context: context(&store, PUBLISHED + 1, "z-retired/end", 1),
                agent_id: "z-retired".into(),
            })
            .unwrap();
        let retired = Some(AgentLibraryLifecycle::Retired);
        let page = store.list("tenant-a", retired, None, None, false).unwrap();
        assert_eq!(page.entries.len(), 1);
        assert_eq!(page.entries[0].agent_id, "z-retired");
        assert_eq!(page.next_cursor, None);
    }
}
