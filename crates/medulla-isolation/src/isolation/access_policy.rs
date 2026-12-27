use super::*;
#[cfg(feature = "security")]
use std::collections::{HashMap, HashSet};

/// One graph-access question, as the chokepoint receives it. `now_ms` is the
/// clock an elevation's hard expiry is checked against; `graph_owner` decides
/// the tenant graph in the security build's tenant-role leg
/// (MEDULLA-IDENTITY-R765.3) and the Agent owner ACL in the non-RBAC build.
#[derive(Debug, Clone, Copy)]
pub struct AccessQuery<'a> {
    pub agent_id: &'a str,
    pub graph_name: &'a str,
    pub graph_type: GraphType,
    pub graph_owner: Option<&'a str>,
    pub access: AccessLevel,
    pub now_ms: u64,
}

/// Why the chokepoint allowed (or refused) one graph access.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccessBasis {
    Denied,
    /// A System identity, a standing RBAC grant, or (non-security builds) the
    /// ownership ACL.
    Standing,
    /// Allowed only by the named just-in-time elevation (EH-404). Callers
    /// audit every such use.
    Elevation(String),
}

impl AccessBasis {
    pub fn is_allowed(&self) -> bool {
        !matches!(self, Self::Denied)
    }
}

/// Wall-clock milliseconds: the clock an elevation's hard expiry is checked
/// against on every access decision.
pub fn access_clock_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        })
}

/// The dataset node ids one principal owns or stewards in one view, built once per filtering
/// pass (MEDULLA-TYPED-PACKS-R805.3).
#[cfg(feature = "security")]
pub(crate) type StewardMemo = std::cell::OnceCell<std::collections::BTreeSet<String>>;

/// What one filtering pass over the source records of a view remembers.
#[cfg(feature = "security")]
#[derive(Default)]
pub(crate) struct SourceGroupMemo {
    /// The source-group member sets, built once.
    groups: std::cell::OnceCell<std::sync::Arc<medulla_graph_core::rls::SourceGroups>>,
    /// The first millisecond at which time alone closes a record the pass admitted.
    pub(crate) ends_at_ms: std::cell::Cell<Option<u64>>,
    /// The documents of text pieces the pass has decided.
    documents: std::cell::RefCell<HashMap<String, bool>>,
}

#[cfg(feature = "security")]
impl SourceGroupMemo {
    /// Whether the reader sees the row `id` when it is a text piece: `sees` decides its document,
    /// once per pass. `None` when the row is no piece. The markings are asked after the pass.
    pub(crate) fn sees_piece(
        &self,
        view: &medulla_graph_core::graph::GraphView,
        id: &str,
        sees: impl FnOnce(&str) -> bool,
    ) -> Option<bool> {
        let piece = medulla_graph_core::row_markings::piece_of(view.node_properties.get(id)?)?;
        let current = piece.document_id().filter(|document| {
            view.node_properties
                .get(*document)
                .is_some_and(|row| piece.is_current(row))
        });
        Some(current.is_some_and(|document| {
            let known = self.documents.borrow().get(document).copied();
            known.unwrap_or_else(|| {
                let seen = sees(document);
                self.documents
                    .borrow_mut()
                    .insert(document.to_string(), seen);
                seen
            })
        }))
    }
}

/// The one source access decision (MEDULLA-IDENTITY-R706), shared by the layer's own
/// filter and the policy lease's mirror of it. `None` when the node is not a governed
/// source record (it carries no source access properties): the row rules decide it.
/// `Some` is the whole decision for a governed record, taken instead of the row rules,
/// so a record ingested without an owner is still readable by the callers its access
/// properties admit.
#[cfg(feature = "security")]
pub(crate) fn source_gate(
    agent_id: &str,
    is_system: &dyn Fn(&str) -> bool,
    roles: &[String],
    view: &medulla_graph_core::graph::GraphView,
    id: &str,
    groups: &SourceGroupMemo,
) -> Option<bool> {
    use medulla_graph_core::rls;
    let blob = view.node_properties.get(id)?;
    // Cheap byte probe so ungoverned nodes never pay a property decode.
    let key = rls::SOURCE_ACCESS_PUBLIC_KEY.as_bytes();
    if !blob.windows(key.len()).any(|window| window == key) {
        return None;
    }
    let access = rls::source_access(blob)?;
    if is_system(agent_id) {
        return Some(true);
    }
    let stale_after_s = rls::source_acl_stale_after_s();
    let allowed = rls::source_access_verdict(
        &access,
        agent_id,
        roles,
        &mut || {
            groups
                .groups
                .get_or_init(|| std::sync::Arc::new(rls::SourceGroups::from_view(view, is_system)))
                .clone()
        },
        access_clock_ms(),
        stale_after_s,
    )
    .allows();
    if allowed {
        let ends = [
            groups.ends_at_ms.get(),
            rls::access_ends_at_ms(&access, stale_after_s),
        ];
        groups.ends_at_ms.set(ends.into_iter().flatten().min());
    }
    Some(allowed)
}

/// The identity store's id of a role an identity carries in either naming: the store role id
/// itself, or its RBAC projection under the identity crate's RBAC role prefix. A person of the
/// directory carries the projection, so every comparison of a role with a store id reads this.
pub(crate) fn store_role_id(role: &str) -> &str {
    role.strip_prefix(medulla_identity_core_types::identity::RBAC_ROLE_PREFIX)
        .unwrap_or(role)
}

/// What a reader may have read of the connector packs of its tenant: the graph of a pack into a
/// question over all connectors, and what the pack brings, as its agents
/// (MEDULLA-FEDERATED-QUERY-R768). A pack belongs to its whole tenant, so a grant is not needed; an
/// explicit `Deny` on its graph counts here as everywhere. Who the policy does not know reads none.
#[derive(Clone)]
pub struct PackSight(Sight);

#[derive(Clone)]
enum Sight {
    Everything,
    Nothing,
    #[cfg(feature = "security")]
    Ruled(String, crate::rbac_persist::RbacAuthoritySnapshot),
}

impl PackSight {
    /// The work of the engine itself, which asks for nobody.
    pub fn of_the_engine() -> Self {
        Self(Sight::Everything)
    }

    /// A reader that is never asked for a pack.
    pub fn nothing() -> Self {
        Self(Sight::Nothing)
    }

    /// Whether the graph `graph_name` of a pack, and what the pack brings, is shown to the reader.
    pub fn reads(&self, graph_name: &str) -> bool {
        match &self.0 {
            Sight::Everything => true,
            Sight::Nothing => false,
            #[cfg(feature = "security")]
            Sight::Ruled(agent_id, authority) => {
                use medulla_identity_core_types::acl::{GrantEffect, RbacAction, ResourceContext};
                authority
                    .identities()
                    .get(agent_id)
                    .is_some_and(|identity| {
                        let graph = ResourceContext::graph(graph_name);
                        let ruled = || {
                            authority
                                .policy()
                                .evaluate(&identity.roles, &graph, RbacAction::Read)
                        };
                        identity.role == AgentRole::System || ruled() != Some(GrantEffect::Deny)
                    })
            }
        }
    }
}

impl IsolationLayer {
    pub fn check_access(
        &self,
        agent_id: &str,
        graph_name: &str,
        graph_type: GraphType,
        graph_owner: Option<&str>,
        access: AccessLevel,
    ) -> bool {
        self.access_basis(&AccessQuery {
            agent_id,
            graph_name,
            graph_type,
            graph_owner,
            access,
            now_ms: access_clock_ms(),
        })
        .is_allowed()
    }

    /// The access decision, naming what allowed it. An elevation is consulted
    /// only when no standing grant decided: an explicit RBAC `Deny` is never
    /// overridden by an elevation.
    pub fn access_basis(&self, query: &AccessQuery<'_>) -> AccessBasis {
        #[cfg(feature = "security")]
        {
            let Some(store) = self.persist.as_ref() else {
                return AccessBasis::Denied;
            };
            let Ok(authority) = store.authority_snapshot() else {
                return AccessBasis::Denied;
            };
            let Some(identity) = authority.identities().get(query.agent_id) else {
                return AccessBasis::Denied;
            };
            if identity.role == AgentRole::System {
                return AccessBasis::Standing;
            }
            Self::check_non_system_access(authority.policy(), identity, query)
        }
        #[cfg(not(feature = "security"))]
        {
            let Some(identity) = self.agents.get(query.agent_id) else {
                return AccessBasis::Denied;
            };
            if identity.role == AgentRole::System {
                return AccessBasis::Standing;
            }
            self.check_non_system_access(identity, query)
        }
    }

    /// What `agent_id` may read of the connector packs of its tenant, by the rules of now.
    pub fn pack_sight(&self, agent_id: &str) -> PackSight {
        #[cfg(feature = "security")]
        {
            let snapshot = self
                .persist
                .as_ref()
                .map(|store| store.authority_snapshot());
            match snapshot {
                Some(Ok(authority)) if authority.identities().contains_key(agent_id) => {
                    PackSight(Sight::Ruled(agent_id.to_string(), authority))
                }
                _ => PackSight::nothing(),
            }
        }
        // A build without rules denies nobody it knows.
        #[cfg(not(feature = "security"))]
        {
            if self.agents.contains_key(agent_id) {
                PackSight::of_the_engine()
            } else {
                PackSight::nothing()
            }
        }
    }

    /// [`Self::pack_sight`] for one graph.
    pub fn reads_pack_graph(&self, agent_id: &str, graph_name: &str) -> bool {
        self.pack_sight(agent_id).reads(graph_name)
    }

    /// Whether `agent_id` is a provisioned identity holding a tenant role
    /// (MEDULLA-IDENTITY-R763). Read from the same identity source the graph decision
    /// above reads, so an identity the chokepoint does not know holds no role here either.
    pub fn holds_tenant_role(&self, agent_id: &str) -> bool {
        let holds = |identity: &AgentIdentity| {
            identity.roles.iter().any(|role| {
                medulla_identity_core_types_store::store::is_tenant_role(store_role_id(role))
            })
        };
        #[cfg(feature = "security")]
        {
            let Some(store) = self.persist.as_ref() else {
                return false;
            };
            let Ok(authority) = store.authority_snapshot() else {
                return false;
            };
            authority.identities().get(agent_id).is_some_and(holds)
        }
        #[cfg(not(feature = "security"))]
        {
            self.agents.get(agent_id).is_some_and(holds)
        }
    }

    #[cfg(feature = "security")]
    fn check_non_system_access(
        policy: &crate::rbac::RbacPolicy,
        identity: &AgentIdentity,
        query: &AccessQuery<'_>,
    ) -> AccessBasis {
        // Mandatory RBAC means no pre-RBAC ACL fall-through on empty/no-match.
        let context = medulla_identity_core_types::acl::ResourceContext::graph(query.graph_name);
        let (action, elevation_action) = match query.access {
            AccessLevel::Read => (
                medulla_identity_core_types::acl::RbacAction::Read,
                medulla_identity_types::rbac_elevation::ElevationAction::Read,
            ),
            AccessLevel::Write => (
                medulla_identity_core_types::acl::RbacAction::Write,
                medulla_identity_types::rbac_elevation::ElevationAction::Write,
            ),
        };
        match policy.evaluate(&identity.roles, &context, action) {
            Some(medulla_identity_core_types::acl::GrantEffect::Allow) => AccessBasis::Standing,
            Some(medulla_identity_core_types::acl::GrantEffect::Deny) => AccessBasis::Denied,
            None => {
                // MEDULLA-IDENTITY-R765.3: a tenant graph is decided by the
                // caller's role in its recorded owning tenant. The engine's
                // tenant role is that authority, so a member of the owning
                // tenant reads another member's graph with no per-graph
                // grant. The explicit Deny above is absolute — no tenant
                // role, share or elevation overrides it — and the standing
                // Allow above carries the tenant-tree shared-link exception.
                // A Tenant graph whose entry records no owning tenant decides
                // nothing here: it refuses unless an explicit elevation
                // excepts it, and never falls back to the graph name.
                if query.graph_type == GraphType::Tenant
                    && Self::holds_tenant_role_for_owner(identity, query.graph_owner)
                {
                    return AccessBasis::Standing;
                }
                policy
                    .elevations()
                    .permitting(
                        query.agent_id,
                        query.graph_name,
                        elevation_action,
                        query.now_ms,
                    )
                    .map_or(AccessBasis::Denied, |id| {
                        AccessBasis::Elevation(id.to_string())
                    })
            }
        }
    }

    /// MEDULLA-IDENTITY-R765.3: whether `identity` holds the engine-issued
    /// tenant role of the graph's recorded owning tenant — the role of
    /// [`medulla_identity_core_types_store::store::tenant_role_id`] in either
    /// naming an identity carries it in: the store role id itself, or its RBAC
    /// projection under the identity crate's RBAC role prefix. The role and the
    /// record may each name the tenant by its id or by its verified scope. A graph whose
    /// entry records no owning tenant holds no tenant here: the leg never
    /// falls back to a name. A name the engine keeps for itself is no tenant,
    /// so no role matches it.
    #[cfg(feature = "security")]
    fn holds_tenant_role_for_owner(identity: &AgentIdentity, owner: Option<&str>) -> bool {
        let Some(owner) = owner.filter(|owner| {
            !owner.trim().is_empty() && !medulla_types::tenant_identity::is_reserved(owner)
        }) else {
            return false;
        };
        let role_id = medulla_identity_core_types_store::store::tenant_role_id(owner);
        identity.roles.iter().any(|role| {
            let role = store_role_id(role);
            role == role_id
                || medulla_identity_core_types_store::store::tenant_of_role(role).is_some_and(
                    |tenant| medulla_types::tenant_identity::same_tenant(tenant, owner),
                )
        })
    }

    #[cfg(not(feature = "security"))]
    fn check_non_system_access(
        &self,
        identity: &AgentIdentity,
        query: &AccessQuery<'_>,
    ) -> AccessBasis {
        let allowed = match query.graph_type {
            GraphType::Commons => true,
            GraphType::Global => query.access == AccessLevel::Read,
            GraphType::Tenant => {
                // MEDULLA-IDENTITY-R765.3 decides tenant graphs by the caller's
                // role in the owning tenant, which only exists under the
                // security feature's policy store. Without it there is no
                // recorded role to decide on, so a tenant graph denies.
                false
            }
            GraphType::Agent => {
                query.graph_owner == Some(query.agent_id)
                    || query
                        .graph_owner
                        .is_some_and(|owner| self.is_manager_of(query.agent_id, owner))
            }
            GraphType::Team => {
                let team_name = query
                    .graph_name
                    .strip_prefix("team:")
                    .unwrap_or(query.graph_name);
                identity.teams.contains(&team_name.to_string())
                    && (query.access == AccessLevel::Read
                        || matches!(identity.role, AgentRole::Manager { .. }))
            }
        };
        if allowed {
            AccessBasis::Standing
        } else {
            AccessBasis::Denied
        }
    }

    /// Whether any `_grants` entry of a row admits `agent_id`: the entry names the agent, or names
    /// a team its registered identity lists (MEDULLA-DURABLE-KERNEL-R085.8).
    #[cfg(feature = "security")]
    fn grants_admit(&self, agent_id: &str, grants: &[String]) -> bool {
        let teams = self
            .agents
            .get(agent_id)
            .map_or(&[][..], |identity| identity.teams.as_slice());
        grants
            .iter()
            .any(|grant| super::grant_admits(grant, agent_id, teams))
    }

    /// Whether `agent_id` may save over the memory document whose head is stored as `row`: its
    /// owner, `System`, or whom the head is shared with for writing, a team it was written for
    /// included. Every other reader only reads it (MEDULLA-DURABLE-KERNEL-R085.12).
    #[cfg(feature = "security")]
    pub fn may_save_document(&self, agent_id: &str, row: &[u8]) -> bool {
        self.is_system(agent_id)
            || row_visibility(row).owner.as_deref() == Some(agent_id)
            || self.granted_right(agent_id, row) >= Some(GrantRight::Write)
    }

    /// Whether `agent_id` writes a row of `visibility` whatever is stated for a share: its owner,
    /// `System`, or who manages the owner. A row nobody owns and a row of a schema are written by
    /// everybody who sees them, as the rights on the graph say.
    #[cfg(feature = "security")]
    pub(super) fn writes_without_share(&self, agent_id: &str, visibility: &RowVisibility) -> bool {
        let mut own = visibility.clone();
        own.grants.clear();
        own.public &= own.owner.is_none();
        self.can_see_row(agent_id, &own)
    }

    /// The right the stored `row` gives `agent_id` by a share, with a name or with everybody.
    #[cfg(feature = "security")]
    pub(super) fn shared_right(
        &self,
        agent_id: &str,
        visibility: &RowVisibility,
        row: &[u8],
    ) -> Option<GrantRight> {
        if !visibility.public {
            return self.granted_right(agent_id, row);
        }
        let row = medulla_types::msgpack::decode_property_object(row).ok()?;
        Some(GrantRight::of(&row, medulla_graph_core::rls::EVERY_READER))
    }

    /// The most that a name in the grants of the stored `row` gives `agent_id`; `None` when no
    /// name admits it.
    #[cfg(feature = "security")]
    pub(super) fn granted_right(&self, agent_id: &str, row: &[u8]) -> Option<GrantRight> {
        let teams = self
            .agents
            .get(agent_id)
            .map_or(&[][..], |identity| identity.teams.as_slice());
        let decoded = medulla_types::msgpack::decode_property_object(row).ok()?;
        row_visibility(row)
            .grants
            .iter()
            .filter(|name| super::grant_admits(name, agent_id, teams))
            .map(|name| GrantRight::of(&decoded, name))
            .max()
    }

    fn is_manager_of(&self, agent_id: &str, subordinate_id: &str) -> bool {
        self.agents.get(agent_id).is_some_and(|identity| {
            matches!(
                &identity.role,
                AgentRole::Manager { subordinates }
                    if subordinates.iter().any(|id| id == subordinate_id)
            )
        })
    }

    /// Every registered agent id, sorted.
    pub fn registered_agent_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.agents.keys().cloned().collect();
        ids.sort();
        ids
    }

    /// The agent ids registered with the `System` role, sorted (MEDULLA-IDENTITY-R760.1).
    pub fn system_agent_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self
            .agents
            .iter()
            .filter(|(_, identity)| identity.role == AgentRole::System)
            .map(|(id, _)| id.clone())
            .collect();
        ids.sort();
        ids
    }

    /// Whether `agent_id` is registered with the `System` role. Ungated like
    /// [`IsolationLayer::system_agent_ids`]: the write guards of the commit chokepoint
    /// (MEDULLA-IDENTITY-R760.4, R760.5) consult it in every feature configuration, and
    /// the lookup is the same registry query either way.
    pub fn is_system(&self, agent_id: &str) -> bool {
        self.agents
            .get(agent_id)
            .is_some_and(|identity| identity.role == AgentRole::System)
    }

    /// The key under which anything this layer filtered for `agent_id` may be kept: the caller
    /// and a digest of the rights the row rules read of it (its role with the agents it manages,
    /// its teams and its roles) and of who is `System`. The digest comes from the layer that filters, and a layer does
    /// not change once a request holds it, so a copy built during a change of rights is kept
    /// under the rights it was built with (MEDULLA-IDENTITY-R943).
    #[cfg(feature = "security")]
    pub fn read_key(&self, agent_id: &str) -> String {
        use sha2::Digest as _;
        let rights = self.agents.get(agent_id).map(|identity| {
            let sorted = |names: &[String]| {
                let mut names = names.to_vec();
                names.sort_unstable();
                names.dedup();
                names
            };
            let role = match &identity.role {
                AgentRole::Manager { subordinates } => AgentRole::Manager {
                    subordinates: sorted(subordinates),
                },
                other => other.clone(),
            };
            (role, sorted(&identity.teams), sorted(&identity.roles))
        });
        // A source group brought in by `System` counts for every record.
        let systems: std::collections::BTreeSet<&String> = self
            .agents
            .iter()
            .filter(|(_, identity)| identity.role == AgentRole::System)
            .map(|(id, _)| id)
            .collect();
        // The Debug form names every field, so two different sets of rights never read alike.
        let digest = sha2::Sha256::digest(format!("{rights:?}{systems:?}").as_bytes());
        format!("{agent_id}\u{1f}{}", hex::encode(digest))
    }

    #[cfg(feature = "security")]
    pub fn can_see_row(&self, agent_id: &str, visibility: &RowVisibility) -> bool {
        // MEDULLA-IDENTITY-R760.3: the engine maintenance principal sees no user row. Its
        // rights stop at engine-internal and derived stores, which its role grants and a
        // row visibility never opens. A schema row is structural, not user data; a row the
        // principal owns is the engine's own.
        if super::maintenance::is_maintenance(agent_id) {
            return visibility.schema
                || visibility.owner.as_deref() == Some(super::maintenance::MAINTENANCE_AGENT);
        }
        let Some(owner) = visibility.owner.as_deref() else {
            return self.is_system(agent_id)
                || visibility.schema
                || (visibility.tagged && visibility.public)
                || self.grants_admit(agent_id, &visibility.grants);
        };
        self.is_system(agent_id)
            || visibility.schema
            || visibility.public
            || owner == agent_id
            || self.grants_admit(agent_id, &visibility.grants)
            || self.is_manager_of(agent_id, owner)
    }

    #[cfg(feature = "security")]
    pub fn can_see_node(
        &self,
        agent_id: &str,
        view: &medulla_graph_core::graph::GraphView,
        id: &str,
    ) -> bool {
        self.can_see_node_with_groups(
            agent_id,
            view,
            id,
            &SourceGroupMemo::default(),
            &std::cell::OnceCell::new(),
        )
    }

    /// The row decision followed by the source access gate (MEDULLA-IDENTITY-R706).
    /// `groups` memoizes the view's source-group member sets for one filtering pass.
    #[cfg(feature = "security")]
    fn can_see_node_with_groups(
        &self,
        agent_id: &str,
        view: &medulla_graph_core::graph::GraphView,
        id: &str,
        groups: &SourceGroupMemo,
        stewards: &StewardMemo,
    ) -> bool {
        if let Some(seen) = groups.sees_piece(view, id, |document| {
            self.can_see_node_with_groups(agent_id, view, document, groups, stewards)
        }) {
            return seen;
        }
        let mut visibility = view
            .visibility_index
            .get(id)
            .cloned()
            .or_else(|| {
                view.node_properties
                    .get(id)
                    .map(|blob| row_visibility(blob))
            })
            .unwrap_or_else(RowVisibility::default_public);
        // A governed source record is decided by the source gate alone; every other
        // row, an unowned untagged one included, by the row rules.
        if let Some(allowed) = self.source_gate_allows(agent_id, view, id, groups) {
            return allowed;
        }
        visibility.schema = view.schema_node_ids.contains(id);
        // The stewardship row rule (MEDULLA-TYPED-PACKS-R805.3): a principal who owns or
        // stewards this dataset by the view's own assignment nodes sees it, whoever owns it.
        self.can_see_row(agent_id, &visibility)
            || stewards
                .get_or_init(|| {
                    super::steward_rows::stewarded_assets(
                        agent_id,
                        view.node_properties.values().map(|blob| blob.as_slice()),
                    )
                })
                .contains(id)
    }

    /// The source access decision for one row held as a property blob (MEDULLA-IDENTITY-R706),
    /// for a point read that has no view of the graph: `None` when the row is not a governed
    /// source record, else the whole decision. `groups` builds the group member sets only when a
    /// group reference has to expand.
    #[cfg(feature = "security")]
    pub fn source_gate_for_blob(
        &self,
        agent_id: &str,
        blob: &[u8],
        groups: &mut dyn FnMut() -> std::sync::Arc<medulla_graph_core::rls::SourceGroups>,
    ) -> Option<bool> {
        use medulla_graph_core::rls;
        let key = rls::SOURCE_ACCESS_PUBLIC_KEY.as_bytes();
        if !blob.windows(key.len()).any(|window| window == key) {
            return None;
        }
        let access = rls::source_access(blob)?;
        if self.is_system(agent_id) {
            return Some(true);
        }
        let roles: &[String] = self
            .agents
            .get(agent_id)
            .map_or(&[], |identity| identity.roles.as_slice());
        Some(
            rls::source_access_verdict(
                &access,
                agent_id,
                roles,
                groups,
                access_clock_ms(),
                rls::source_acl_stale_after_s(),
            )
            .allows(),
        )
    }

    /// Whether the caller sees one row held as a property blob, for a reader that has no view
    /// of the graph: the decision [`Self::filter_view`] takes for the same row. `groups` and
    /// `stewards`, whether the caller is a steward of this row, are asked only when the row
    /// needs them.
    #[cfg(feature = "security")]
    pub fn admits_row(
        &self,
        agent_id: &str,
        blob: &[u8],
        is_schema: bool,
        groups: &mut dyn FnMut() -> std::sync::Arc<medulla_graph_core::rls::SourceGroups>,
        stewards: impl FnOnce() -> bool,
    ) -> bool {
        if let Some(allowed) = self.source_gate_for_blob(agent_id, blob, groups) {
            return allowed;
        }
        let mut visibility = row_visibility(blob);
        visibility.schema = is_schema;
        self.can_see_row(agent_id, &visibility) || stewards()
    }

    /// Whether `agent_id` may read the content of a row held as a property blob by the row
    /// rules and the source access gate, as a reader that holds the markings `held`. It knows no
    /// principal and no source group, so a row that one keeps to itself is not read, nor one that
    /// only a group opens.
    #[cfg(feature = "security")]
    pub fn reads_content(
        &self,
        agent_id: &str,
        blob: &[u8],
        held: &std::collections::BTreeSet<String>,
    ) -> bool {
        self.admits_row(agent_id, blob, false, &mut Default::default, || false)
            && medulla_graph_core::row_markings::withheld_by_markings(blob, held).is_none()
            && !super::principal_rows::blob_kept_from("", blob, || None, agent_id)
    }

    /// The source access gate: a governed source record is visible only to a caller its
    /// access properties admit; group references expand through the view's `source_group`
    /// nodes. A System caller bypasses it, as it bypasses every row rule.
    #[cfg(feature = "security")]
    fn source_gate_allows(
        &self,
        agent_id: &str,
        view: &medulla_graph_core::graph::GraphView,
        id: &str,
        groups: &SourceGroupMemo,
    ) -> Option<bool> {
        let roles: &[String] = self
            .agents
            .get(agent_id)
            .map_or(&[], |identity| identity.roles.as_slice());
        source_gate(
            agent_id,
            &|agent| self.is_system(agent),
            roles,
            view,
            id,
            groups,
        )
    }

    /// Narrow `view` to what `agent_id` may see by the row rules, for a reader that holds no
    /// marking and names no principal: the content of a marked row is withheld
    /// (MEDULLA-IDENTITY-R944), and a row a principal keeps to itself is removed. A request reads
    /// through its verified authority, which knows both.
    #[cfg(feature = "security")]
    pub fn filter_view(&self, agent_id: &str, view: &mut medulla_graph_core::graph::GraphView) {
        let held = std::collections::BTreeSet::new();
        view.narrow_also_by_now(|view| {
            self.filter_rows(agent_id, view, None);
            medulla_graph_core::row_markings::withhold_marked_rows(view, &held);
        });
    }

    /// Remove from `view` the rows `agent_id`, who reads for `principal`, does not see. The caller
    /// withholds the marked rows afterwards, when it has asked everything else about a row: the
    /// notice of a withheld row names neither its owner nor its tenant.
    #[cfg(feature = "security")]
    pub fn filter_rows(
        &self,
        agent_id: &str,
        view: &mut medulla_graph_core::graph::GraphView,
        principal: Option<&super::principal_rows::ReadPrincipal>,
    ) {
        let groups = SourceGroupMemo::default();
        let stewards = std::cell::OnceCell::new();
        let hidden: HashSet<String> = view
            .node_map
            .keys()
            .filter(|id| !self.can_see_node_with_groups(agent_id, view, id, &groups, &stewards))
            .cloned()
            .collect();
        for id in &hidden {
            if let Some(index) = view.node_map.remove(id) {
                view.graph.remove_node(index);
            }
            view.node_properties.remove(id);
        }
        view.edge_properties
            .retain(|(source, target), _| !hidden.contains(source) && !hidden.contains(target));
        super::principal_rows::remove_kept_rows(view, principal, agent_id);
        view.reader = self.read_key(agent_id);
        view.kept_until_ms = [view.kept_until_ms, groups.ends_at_ms.get()]
            .into_iter()
            .flatten()
            .min();
    }

    pub fn has_admin_capability(&self, agent_id: &str) -> bool {
        #[cfg(feature = "security")]
        {
            let Some(store) = self.persist.as_ref() else {
                return false;
            };
            let Ok(authority) = store.authority_snapshot() else {
                return false;
            };
            let Some(identity) = authority.identities().get(agent_id) else {
                return false;
            };
            if identity.role == AgentRole::System {
                return true;
            }
            let context = medulla_identity_core_types::acl::ResourceContext::graph("__admin__");
            matches!(
                authority.policy().evaluate(
                    &identity.roles,
                    &context,
                    medulla_identity_core_types::acl::RbacAction::Admin,
                ),
                Some(medulla_identity_core_types::acl::GrantEffect::Allow)
            )
        }
        #[cfg(not(feature = "security"))]
        self.agents
            .get(agent_id)
            .is_some_and(|identity| identity.role == AgentRole::System)
    }

    /// Whether `agent_id` holds `action` on `graph_name` by its own standing: the System role, or
    /// a stored Allow through a role that is no tenant role. A Deny of any of its roles wins. A
    /// membership in a tenant and an elevation are no standing right (MEDULLA-IDENTITY-R763.4).
    pub fn holds_standing_right(
        &self,
        agent_id: &str,
        graph_name: &str,
        action: medulla_identity_core_types::acl::RbacAction,
    ) -> bool {
        #[cfg(feature = "security")]
        {
            use medulla_identity_core_types::acl::{GrantEffect, ResourceContext};
            let Some(store) = self.persist.as_ref() else {
                return false;
            };
            let Ok(authority) = store.authority_snapshot() else {
                return false;
            };
            let Some(identity) = authority.identities().get(agent_id) else {
                return false;
            };
            if identity.role == AgentRole::System {
                return true;
            }
            let policy = authority.policy();
            let resource = ResourceContext::graph(graph_name);
            let standing = policy
                .expand_roles(&identity.roles)
                .into_iter()
                .filter(|role| {
                    !medulla_identity_core_types_store::store::is_tenant_role(store_role_id(role))
                })
                .collect::<Vec<_>>();
            policy.evaluate(&identity.roles, &resource, action) == Some(GrantEffect::Allow)
                && policy.grants().iter().any(|grant| {
                    grant.effect == GrantEffect::Allow
                        && grant.action == action
                        && grant.resource.matches(&resource)
                        && standing.contains(&grant.role)
                })
        }
        #[cfg(not(feature = "security"))]
        {
            let _ = (graph_name, action);
            self.agents
                .get(agent_id)
                .is_some_and(|identity| identity.role == AgentRole::System)
        }
    }
}

#[cfg(all(test, feature = "security"))]
mod standing_right_tests {
    use super::*;
    use crate::isolation::{AgentIdentity, AgentRole};
    use medulla_identity_core_types::acl::{Grant, GrantEffect, RbacAction, ResourceSelector};

    const GRAPH: &str = "__control__";

    fn grant(role: &str, resource: ResourceSelector, effect: GrantEffect) -> Grant {
        Grant {
            role: role.into(),
            resource,
            action: RbacAction::Admin,
            effect,
        }
    }

    // spec: MEDULLA-IDENTITY-R763.4
    #[test]
    fn a_standing_right_is_a_stored_grant_of_a_role_that_is_no_tenant_role() {
        let mut layer = IsolationLayer::new();
        let control = || ResourceSelector::Graph(GRAPH.into());
        for (role, resource, effect) in [
            ("idm:administrator", control(), GrantEffect::Allow),
            ("tenant:alpha", control(), GrantEffect::Allow),
            ("idm:barred", control(), GrantEffect::Deny),
            (
                "idm:elsewhere",
                ResourceSelector::Graph("other".into()),
                GrantEffect::Allow,
            ),
        ] {
            layer.add_grant(grant(role, resource, effect));
        }
        for (agent, role, roles, expected) in [
            ("system", AgentRole::System, vec![], true),
            (
                "admin",
                AgentRole::Agent,
                vec!["tenant:beta", "idm:administrator"],
                true,
            ),
            ("member", AgentRole::Agent, vec!["tenant:alpha"], false),
            (
                "barred",
                AgentRole::Agent,
                vec!["idm:administrator", "idm:barred"],
                false,
            ),
            ("elsewhere", AgentRole::Agent, vec!["idm:elsewhere"], false),
        ] {
            layer.register_agent(AgentIdentity {
                agent_id: agent.into(),
                role,
                teams: Vec::new(),
                roles: roles.into_iter().map(str::to_string).collect(),
            });
            let holds = |action| layer.holds_standing_right(agent, GRAPH, action);
            assert_eq!(holds(RbacAction::Admin), expected, "{agent}");
            assert_eq!(holds(RbacAction::Read), agent == "system", "{agent}");
        }
        assert!(!layer.holds_standing_right("unknown", GRAPH, RbacAction::Admin));
    }
}

#[cfg(all(test, feature = "security"))]
mod source_gate_blob_tests {
    use super::*;
    use crate::isolation::{AgentIdentity, AgentRole};
    use serde_json::json;

    fn blob(value: serde_json::Value) -> Vec<u8> {
        rmp_serde::to_vec_named(&value).unwrap()
    }

    fn no_groups() -> std::sync::Arc<medulla_graph_core::rls::SourceGroups> {
        std::sync::Arc::new(medulla_graph_core::rls::SourceGroups::default())
    }

    // spec: MEDULLA-DURABLE-KERNEL-R085.8
    #[test]
    fn a_team_grant_admits_every_member_of_the_team_and_no_one_else() {
        let mut layer = IsolationLayer::new();
        for (id, teams) in [
            ("alpha", vec!["sync-a"]),
            ("beta", vec!["sync-a"]),
            ("gamma", vec!["sync-b"]),
            ("delta", vec![]),
        ] {
            layer.register_agent(AgentIdentity {
                agent_id: id.to_string(),
                role: AgentRole::Agent,
                teams: teams.into_iter().map(str::to_string).collect(),
                roles: vec![],
            });
        }
        // The row alpha wrote as a member of `sync-a`: owner stamp, then the group stamp.
        let written = crate::isolation::stamp_owner_id_if_absent(
            &blob(json!({"doc_id": "notes/a.md"})),
            "alpha",
        )
        .expect("the owner is stamped");
        let teams = ["sync-a".to_string()];
        let grouped = crate::isolation::stamp_team_grants_if_absent(&written, &teams)
            .expect("the group is stamped");
        let visibility = medulla_graph_core::rls::row_visibility(&grouped);
        // The owner and the other member of the team read it; a member of another team, a client
        // with no team and an unregistered client read nothing.
        assert!(layer.can_see_row("alpha", &visibility));
        assert!(layer.can_see_row("beta", &visibility));
        assert!(!layer.can_see_row("gamma", &visibility));
        assert!(!layer.can_see_row("delta", &visibility));
        assert!(!layer.can_see_row("stranger", &visibility));
        // A writer with no team, or with several, declares no group: the row stays its own.
        let several = ["sync-a".to_string(), "sync-b".to_string()];
        for undeclared in [&[][..], &several[..]] {
            let own = crate::isolation::stamp_team_grants_if_absent(&written, undeclared)
                .expect("the row is stamped private");
            let visibility = medulla_graph_core::rls::row_visibility(&own);
            assert!(layer.can_see_row("alpha", &visibility));
            for other in ["beta", "gamma", "delta", "stranger"] {
                assert!(!layer.can_see_row(other, &visibility), "{other}");
            }
        }
        // A row that already carries a scope is never regrouped.
        assert!(crate::isolation::stamp_team_grants_if_absent(&grouped, &teams).is_none());
    }

    // spec: MEDULLA-IDENTITY-R706
    #[test]
    fn a_point_read_applies_the_source_gate_to_a_governed_record() {
        let mut layer = IsolationLayer::new();
        layer.register_agent(AgentIdentity {
            agent_id: "reader".to_string(),
            role: AgentRole::Agent,
            teams: vec![],
            roles: vec!["auditor".to_string()],
        });
        layer.register_agent(AgentIdentity {
            agent_id: "plain".to_string(),
            role: AgentRole::Agent,
            teams: vec![],
            roles: vec![],
        });
        let quarantine = blob(json!({
            "source_access_public": false,
            "source_access_read_roles": ["auditor"],
        }));
        let gate =
            |agent: &str, bytes: &[u8]| layer.source_gate_for_blob(agent, bytes, &mut no_groups);
        // A restricted record is refused to a caller its access properties do not admit.
        assert_eq!(gate("plain", &quarantine), Some(false));
        assert_eq!(gate("reader", &quarantine), Some(true));
        // A public source record is open; a row with no source access is left to the row rules.
        assert_eq!(
            gate("plain", &blob(json!({"source_access_public": true}))),
            Some(true)
        );
        assert_eq!(gate("plain", &blob(json!({"name": "x"}))), None);
    }
}

/// MEDULLA-IDENTITY-R765.3: the tenant-role leg of the one access decision.
#[cfg(all(test, feature = "security"))]
mod tests {
    use super::*;
    use medulla_identity_core_types::acl::{
        Grant, GrantEffect, RbacAction, ResourceSelector, Role,
    };

    fn member(layer: &mut IsolationLayer, id: &str, roles: &[&str]) {
        layer
            .try_register_agent(AgentIdentity {
                agent_id: id.to_string(),
                role: AgentRole::Agent,
                teams: Vec::new(),
                roles: roles.iter().map(|role| role.to_string()).collect(),
            })
            .unwrap();
    }

    // spec: MEDULLA-IDENTITY-R765.3
    #[test]
    fn a_member_is_known_by_the_tenant_id_and_by_the_tenant_scope() {
        use medulla_types::tenant_identity::tenant_scope_of;
        let mut layer = IsolationLayer::new();
        let (id, scope) = ("acme".to_string(), tenant_scope_of("acme"));
        member(&mut layer, "by-id", &["tenant:acme"]);
        member(&mut layer, "by-scope", &[&format!("tenant:{scope}")]);
        member(&mut layer, "projected", &["idm:tenant:acme"]);
        member(&mut layer, "other", &["tenant:bravo"]);
        let other_scope = format!("tenant:{}", tenant_scope_of("bravo"));
        member(&mut layer, "other-scope", &[&other_scope]);
        member(
            &mut layer,
            "no-tenant",
            &["tenant:", "acme", "tenants:acme"],
        );
        for owner in [&id, &scope] {
            for (agent, admitted) in [
                ("by-id", true),
                ("by-scope", true),
                ("projected", true),
                ("other", false),
                ("other-scope", false),
                ("no-tenant", false),
            ] {
                for access in [AccessLevel::Read, AccessLevel::Write] {
                    assert_eq!(
                        layer.check_access(
                            agent,
                            "tenant__acme",
                            GraphType::Tenant,
                            Some(owner),
                            access
                        ),
                        admitted,
                        "{agent} on a graph of {owner}"
                    );
                }
            }
        }
    }

    // spec: MEDULLA-IDENTITY-R777
    #[test]
    fn no_role_matches_a_name_of_the_engine() {
        use medulla_types::tenant_identity::tenant_scope_of;
        for reserved in ["__shard__", "__shard_control__", "__engine__"] {
            let mut layer = IsolationLayer::new();
            let scope = tenant_scope_of(reserved);
            member(&mut layer, "by-id", &[&format!("tenant:{reserved}")]);
            member(&mut layer, "by-scope", &[&format!("tenant:{scope}")]);
            for agent in ["by-id", "by-scope"] {
                for owner in [reserved, scope.as_str()] {
                    assert!(
                        !layer.check_access(
                            agent,
                            "graph",
                            GraphType::Tenant,
                            Some(owner),
                            AccessLevel::Read
                        ),
                        "{agent} on a graph of {owner}"
                    );
                }
            }
        }
    }

    // spec: MEDULLA-IDENTITY-R765.3
    #[test]
    fn a_deny_on_a_tenant_role_refuses_members_of_either_spelling() {
        use medulla_types::tenant_identity::tenant_scope_of;
        let by_id = "tenant:acme".to_string();
        let by_scope = format!("tenant:{}", tenant_scope_of("acme"));
        let projected = format!("idm:{by_id}");
        let scope = tenant_scope_of("acme");
        let selector = |graph: &str| ResourceSelector::Graph(graph.to_string());
        for held in [&by_id, &by_scope, &projected] {
            for denied in [&by_id, &by_scope, &projected] {
                let mut layer = IsolationLayer::new();
                member(&mut layer, "member", &[held]);
                member(&mut layer, "other", &["tenant:bravo"]);
                let mut grant = |role: &str, graph: &str, effect| {
                    layer
                        .try_add_grant(Grant {
                            role: role.to_string(),
                            resource: selector(graph),
                            action: RbacAction::Read,
                            effect,
                        })
                        .unwrap();
                };
                grant(denied, "closed", GrantEffect::Deny);
                // An Allow of the same breadth on the role the member holds does not win.
                grant(held, "both", GrantEffect::Allow);
                grant(denied, "both", GrantEffect::Deny);
                // A Deny on one tenant's role is no Deny for a member of another.
                grant("tenant:bravo", "both", GrantEffect::Allow);
                let reads = |agent: &str, graph: &str, owner: &str| {
                    layer.check_access(
                        agent,
                        graph,
                        GraphType::Tenant,
                        Some(owner),
                        AccessLevel::Read,
                    )
                };
                for owner in ["acme", scope.as_str()] {
                    let case = format!("holds {held}, denied {denied}, owner {owner}");
                    assert!(reads("member", "open", owner), "{case}");
                    assert!(!reads("member", "closed", owner), "{case}");
                    assert!(!reads("member", "both", owner), "{case}");
                    assert!(reads("other", "both", owner), "{case}");
                }
            }
        }
    }

    // spec: MEDULLA-IDENTITY-R765.3
    #[test]
    fn a_role_named_by_a_digest_opens_only_a_graph_recorded_under_the_tenant_id() {
        use medulla_types::tenant_identity::tenant_scope_of;
        let tenant = "Acme Works";
        let role = medulla_identity_core_types_store::store::tenant_role_id(tenant);
        assert!(role.starts_with("tenant-sha256:"), "{role}");
        let mut layer = IsolationLayer::new();
        member(&mut layer, "member", &[&role]);
        let scope = tenant_scope_of(tenant);
        for (owner, admitted) in [(tenant, true), (scope.as_str(), false)] {
            assert_eq!(
                layer.check_access(
                    "member",
                    "graph",
                    GraphType::Tenant,
                    Some(owner),
                    AccessLevel::Read
                ),
                admitted,
                "{owner}"
            );
        }
        // A Deny in one of the two forms holds for a member in the other.
        member(&mut layer, "plain", &["tenant:Acme Works"]);
        let reads = |layer: &IsolationLayer, agent: &str| {
            let owner = Some(tenant);
            layer.check_access(agent, "shut", GraphType::Tenant, owner, AccessLevel::Read)
        };
        assert!(reads(&layer, "plain") && reads(&layer, "member"));
        for denied in ["tenant:Acme Works", role.as_str()] {
            let mut layer = IsolationLayer::new();
            member(&mut layer, "member", &[&role]);
            member(&mut layer, "plain", &["tenant:Acme Works"]);
            layer
                .try_add_grant(Grant {
                    role: denied.to_string(),
                    resource: ResourceSelector::Graph("shut".to_string()),
                    action: RbacAction::Read,
                    effect: GrantEffect::Deny,
                })
                .unwrap();
            assert!(
                !reads(&layer, "plain") && !reads(&layer, "member"),
                "{denied}"
            );
        }
    }

    // spec: MEDULLA-FEDERATED-QUERY-R768
    #[test]
    fn a_pack_graph_is_read_unless_a_rule_denies_it_or_the_reader_is_unknown() {
        let mut layer = IsolationLayer::new();
        member(&mut layer, "member", &["tenant:acme"]);
        layer.try_add_role(Role::new("tenant:acme")).unwrap();
        layer
            .try_add_grant(Grant {
                role: "tenant:acme".to_string(),
                resource: ResourceSelector::Graph("pack__shut".to_string()),
                action: RbacAction::Read,
                effect: GrantEffect::Deny,
            })
            .unwrap();
        assert!(layer.reads_pack_graph("member", "pack__open"));
        assert!(!layer.reads_pack_graph("member", "pack__shut"));
        assert!(!layer.reads_pack_graph("nobody", "pack__open"));
    }

    // spec: MEDULLA-IDENTITY-R765.3
    #[test]
    fn a_member_reads_another_members_tenant_graph_and_an_explicit_deny_wins() {
        let mut layer = IsolationLayer::new();
        // The graph member-c created: its registry entry records the owning
        // tenant (MEDULLA-IDENTITY-R765.1), never the creator.
        let graph = "tenant__acme__default";
        // member-a and member-c hold the engine tenant role of `acme`;
        // member-b holds the tenant role of another tenant; admin-a holds an
        // ordinary admin role beside its tenant role.
        member(&mut layer, "member-a", &["tenant:acme"]);
        member(&mut layer, "member-c", &["tenant:acme"]);
        member(&mut layer, "member-b", &["tenant:bravo"]);
        member(&mut layer, "admin-a", &["tenant:acme", "tenant-admin:acme"]);
        layer.try_add_role(Role::new("tenant-admin:acme")).unwrap();

        // A member of the owning tenant reads another member's graph with no
        // per-graph grant: the recorded owner and the caller's tenant role
        // decide the access.
        assert!(
            layer.check_access(
                "member-a",
                graph,
                GraphType::Tenant,
                Some("acme"),
                AccessLevel::Read
            ),
            "a member of the owning tenant reads the tenant's graph"
        );

        // A member of another tenant is refused ACCESS_DENIED.
        assert!(
            !layer.check_access(
                "member-b",
                graph,
                GraphType::Tenant,
                Some("acme"),
                AccessLevel::Read
            ),
            "another tenant's member is refused"
        );

        // A Tenant graph whose entry records no owning tenant refuses: the
        // decision never falls back to the graph name.
        assert!(
            !layer.check_access(
                "member-a",
                graph,
                GraphType::Tenant,
                None,
                AccessLevel::Read
            ),
            "a graph without a recorded owner refuses"
        );

        // An explicit RBAC Deny refuses even the owning tenant's admin: the
        // Deny is evaluated before the tenant role decides, and no tenant
        // role overrides it. The Deny names the admin's own role, so the
        // ordinary member's tenant role stands.
        layer
            .try_add_grant(Grant {
                role: "tenant-admin:acme".to_string(),
                resource: ResourceSelector::Graph(graph.to_string()),
                action: RbacAction::Read,
                effect: GrantEffect::Deny,
            })
            .unwrap();
        assert!(
            !layer.check_access(
                "admin-a",
                graph,
                GraphType::Tenant,
                Some("acme"),
                AccessLevel::Read
            ),
            "an explicit Deny refuses even the owning tenant's admin"
        );
        assert!(
            layer.check_access(
                "member-a",
                graph,
                GraphType::Tenant,
                Some("acme"),
                AccessLevel::Read
            ),
            "the Deny is the admin role's and leaves the ordinary member standing"
        );
    }
}
