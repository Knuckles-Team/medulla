//! The share transition of one node (MEDULLA-IDENTITY-R023.13.2).
//!
//! [`share_transition`] is the one pure function that decides how a `ShareGrant`
//! or `ShareRevoke` changes the share keys of a node: `_shared_scope` and `_grants`. It reads nothing but the node's current share state and
//! the acting principal, so its cost is O(g) in the grantee count and it never
//! scans the graph. The committed keys are the only visibility store; row-level
//! security reads them from the node (`row_visibility`).
//!
//! Only the owner (`_owner_id`), a `kg:admin` holder or a verified product delegate
//! ([`ShareDelegation`], MEDULLA-TYPED-PACKS-R805.3) may change a scope.
//! A commons share is the node's own `_shared_scope = commons`: no second copy of the node
//! exists, so nothing can diverge from it and nothing needs reconciling.

use medulla_graph_core::rls::{GrantRight, EVERY_READER};
use medulla_identity_core_types_relations::segment::ShareScope;
use std::collections::BTreeMap;
use {medulla_identity_core_types::acl::ShareGrant, medulla_identity_core_types::acl::ShareRevoke};

/// The node key of the share scope: `private`, `org` or `commons`.
pub const SHARED_SCOPE_KEY: &str = "_shared_scope";
/// The node key of the named grantees.
pub const GRANTS_KEY: &str = "_grants";
/// The node key of what each named grantee may do (MEDULLA-IDENTITY-R760.35).
pub const GRANT_RIGHTS_KEY: &str = medulla_graph_core::rls::RLS_GRANT_RIGHTS_KEY;
/// The node key of the owner.
pub const OWNER_ID_KEY: &str = "_owner_id";

/// The `_shared_scope` value of a node nobody else may read.
pub const SCOPE_PRIVATE: &str = "private";
/// The `_shared_scope` value of a node shared inside the owner's tenant: with the readers it
/// names, or with every member when it names no list.
pub const SCOPE_ORG: &str = "org";
/// The `_shared_scope` value of a node promoted to the commons.
pub const SCOPE_COMMONS: &str = "commons";

/// One share change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShareOp {
    Grant(ShareGrant),
    Revoke(ShareRevoke),
}

impl ShareOp {
    fn node_id(&self) -> &str {
        match self {
            Self::Grant(grant) => &grant.node_id,
            Self::Revoke(revoke) => &revoke.node_id,
        }
    }
}

/// The share keys of one node, as committed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareState {
    pub node_id: String,
    /// `_owner_id`; `None` for a node nobody owns.
    pub owner_id: Option<String>,
    /// `_shared_scope`.
    pub shared_scope: String,
    /// `_grants`: the named grantees, sorted.
    pub grants: Vec<String>,
    /// `_grant_rights`: what each of [`Self::grants`] may do, or everybody the node is open to.
    pub rights: BTreeMap<String, GrantRight>,
    /// The share is with [`Self::grants`] only. It stays so when the last name is withdrawn:
    /// then only the owner reads the node.
    pub named: bool,
}

impl ShareState {
    /// A private node with no grants and no commons copy.
    pub fn private(node_id: &str, owner_id: Option<&str>) -> Self {
        Self {
            node_id: node_id.to_string(),
            owner_id: owner_id.map(str::to_string),
            shared_scope: SCOPE_PRIVATE.to_string(),
            grants: Vec::new(),
            rights: BTreeMap::new(),
            named: false,
        }
    }

    /// The teams the node was written for. Their right stays until the share is withdrawn.
    fn teams(&self) -> impl Iterator<Item = &String> {
        self.rights
            .iter()
            .filter(|(_, right)| **right == GrantRight::WriteAndRemove)
            .map(|(name, _)| name)
    }

    /// The names that may change the node by a share for writing.
    pub fn writers(&self) -> Vec<String> {
        self.rights
            .iter()
            .filter(|(_, right)| **right == GrantRight::Write)
            .map(|(name, _)| name.clone())
            .collect()
    }

    /// Whether every member of the tenant reads the node.
    pub fn open_to_tenant(&self) -> bool {
        !self.named && (self.shared_scope == SCOPE_ORG || self.shared_scope == SCOPE_COMMONS)
    }
}

/// The authority a verified data-product role lends to one share change
/// (MEDULLA-TYPED-PACKS-R805.3). The caller of [`share_transition`] sets it only after it
/// verified the principal against the product's owner or the stewardship store; a share by
/// such a delegate is accepted on that role alone and the role is named in the audit entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShareDelegation {
    /// The principal is the owner of this data product.
    ProductOwner { product: String },
    /// The principal is an owner or steward of this product's datasets by the stewardship store.
    ProductSteward { product: String },
}

impl ShareDelegation {
    /// The audit reason text: `product_owner:<id>` or `product_steward:<id>`.
    pub fn reason(&self) -> String {
        match self {
            Self::ProductOwner { product } => format!("product_owner:{product}"),
            Self::ProductSteward { product } => format!("product_steward:{product}"),
        }
    }
}

/// Who asks for the change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareActor {
    pub principal_id: String,
    /// Whether the caller holds `kg:admin`.
    pub admin: bool,
    /// The verified product role the caller acts under, when it has one.
    pub delegation: Option<ShareDelegation>,
}

/// Why an actor may change a share.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShareAuthority {
    /// The actor owns the node.
    Owner,
    /// The actor holds `kg:admin`.
    Admin,
    /// The actor acts under a verified product role.
    Delegate(ShareDelegation),
}

impl ShareAuthority {
    /// The audit reason text: `owner`, `admin` or the delegation's reason.
    pub fn reason(&self) -> String {
        match self {
            Self::Owner => "owner".to_string(),
            Self::Admin => "admin".to_string(),
            Self::Delegate(delegation) => delegation.reason(),
        }
    }
}

/// The authority under which `actor` may change the share of `current`: the owner first,
/// then `kg:admin`, then a verified product role. `None` means the actor may not.
pub fn share_authority(current: &ShareState, actor: &ShareActor) -> Option<ShareAuthority> {
    if current.owner_id.as_deref() == Some(actor.principal_id.as_str()) {
        Some(ShareAuthority::Owner)
    } else if actor.admin {
        Some(ShareAuthority::Admin)
    } else {
        actor.delegation.clone().map(ShareAuthority::Delegate)
    }
}

/// Why a share change is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShareRefusal {
    /// The actor is neither the owner, a `kg:admin` holder nor a verified product delegate.
    NotOwner,
    /// The operation names another node than the state it applies to.
    NodeMismatch,
    /// A product delegate shares for writing, which only the owner or an administrator does.
    WritersNotOwn,
    /// Everybody may write a node that stays shared with names only.
    NodeIsNamed,
}

impl ShareRefusal {
    /// The registered refusal code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotOwner | Self::WritersNotOwn => "ACCESS_DENIED",
            Self::NodeMismatch | Self::NodeIsNamed => "INVALID_ARGUMENT",
        }
    }
}

impl std::fmt::Display for ShareRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotOwner => write!(
                f,
                "{}: only the owner or a kg:admin holder may change a share",
                self.code()
            ),
            Self::WritersNotOwn => write!(
                f,
                "{}: only the owner or a kg:admin holder may share for writing",
                self.code()
            ),
            Self::NodeIsNamed => write!(
                f,
                "{}: the node is shared with names; revoke the share before everybody may change it",
                self.code()
            ),
            Self::NodeMismatch => write!(
                f,
                "{}: the share names another node than the one it applies to",
                self.code()
            ),
        }
    }
}

/// Decide the share state `op` leaves behind. A refusal changes nothing.
///
/// A grant of `Private` scope clears the grantees; of `Tenant` scope writes
/// `_shared_scope = org` with the named grantees, who are then its only readers beside the owner.
/// No grantee means every member of the owner's tenant, except on a node shared with names: there
/// it withdraws the last of them, and only a revoke makes the node one that can be opened again.
/// With `commons` it writes `_shared_scope = commons`. A revoke clears `_grants`
/// and sets `private`.
///
/// A share is for reading. The grantees among `writers` may change the node, and the node states
/// it for every name (MEDULLA-IDENTITY-R760.35). A team the node was written for stays named with
/// its right while the node is shared with names; a private grant, a commons share and a revoke
/// end it.
pub fn share_transition(
    current: &ShareState,
    op: &ShareOp,
    actor: &ShareActor,
) -> Result<ShareState, ShareRefusal> {
    if op.node_id() != current.node_id {
        return Err(ShareRefusal::NodeMismatch);
    }
    let Some(authority) = share_authority(current, actor) else {
        return Err(ShareRefusal::NotOwner);
    };
    if let (ShareAuthority::Delegate(_), ShareOp::Grant(grant)) = (&authority, op) {
        let writes = |name: &String| current.rights.get(name) >= Some(&GrantRight::Write);
        if !grant.writers.iter().all(writes) {
            return Err(ShareRefusal::WritersNotOwn);
        }
    }
    let mut next = ShareState {
        grants: Vec::new(),
        rights: BTreeMap::new(),
        shared_scope: SCOPE_PRIVATE.to_string(),
        named: false,
        ..current.clone()
    };
    if let ShareOp::Grant(grant) = op {
        match (grant.scope, grant.commons) {
            (ShareScope::Tenant, true) => {
                next.shared_scope = SCOPE_COMMONS.to_string();
            }
            (ShareScope::Tenant, false) => {
                next.shared_scope = SCOPE_ORG.to_string();
                next.rights = grant
                    .grantees
                    .iter()
                    .map(|name| {
                        let writes = grant.writers.contains(name);
                        let right = [GrantRight::Read, GrantRight::Write][usize::from(writes)];
                        (name.clone(), right)
                    })
                    .collect();
                for team in current.teams() {
                    next.rights.insert(team.clone(), GrantRight::WriteAndRemove);
                }
                next.grants = next.rights.keys().cloned().collect();
                next.named = current.named || !next.grants.is_empty();
                if grant.writers.iter().any(|name| name == EVERY_READER) {
                    if next.named {
                        return Err(ShareRefusal::NodeIsNamed);
                    }
                    next.rights
                        .insert(EVERY_READER.to_string(), GrantRight::Write);
                }
            }
            // Private clears everything; Placement is refused when the payload
            // is built, so it never reaches here.
            (ShareScope::Private, _) | (ShareScope::Placement, _) => {}
        }
    }
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NODE: &str = "node-1";

    fn owner() -> ShareActor {
        ShareActor {
            principal_id: "usr:owner".to_string(),
            admin: false,
            delegation: None,
        }
    }

    fn state() -> ShareState {
        ShareState::private(NODE, Some("usr:owner"))
    }

    fn grant(scope: ShareScope, grantees: &[&str]) -> ShareOp {
        ShareOp::Grant(
            ShareGrant::new(
                NODE.to_string(),
                scope,
                grantees.iter().map(|g| g.to_string()).collect(),
            )
            .unwrap(),
        )
    }

    fn commons() -> ShareOp {
        ShareOp::Grant(ShareGrant::commons(NODE.to_string()).unwrap())
    }

    fn revoke() -> ShareOp {
        ShareOp::Revoke(ShareRevoke::new(NODE.to_string()).unwrap())
    }

    // spec: MEDULLA-IDENTITY-R023.13.2
    /// Revoking a share clears every grant and returns the node to the private scope
    /// while the owner stays.
    #[test]
    fn revoke_clears_grants() {
        let shared = share_transition(
            &state(),
            &grant(ShareScope::Tenant, &["usr:b", "usr:a"]),
            &owner(),
        )
        .unwrap();
        assert_eq!(shared.shared_scope, SCOPE_ORG);
        assert_eq!(shared.grants, vec!["usr:a", "usr:b"]);
        let revoked = share_transition(&shared, &revoke(), &owner()).unwrap();
        assert_eq!(revoked.shared_scope, SCOPE_PRIVATE);
        assert!(revoked.grants.is_empty());
        assert_eq!(revoked.owner_id.as_deref(), Some("usr:owner"));
    }

    // spec: MEDULLA-IDENTITY-R023.13.2
    #[test]
    fn grant_writes_scope_and_grantees() {
        let org = share_transition(&state(), &grant(ShareScope::Tenant, &[]), &owner()).unwrap();
        assert_eq!(org.shared_scope, SCOPE_ORG);
        assert!(org.grants.is_empty());
        let named =
            share_transition(&state(), &grant(ShareScope::Tenant, &["usr:a"]), &owner()).unwrap();
        assert_eq!(named.grants, vec!["usr:a"]);
        let back = share_transition(&named, &grant(ShareScope::Private, &[]), &owner()).unwrap();
        assert_eq!(back.shared_scope, SCOPE_PRIVATE);
        assert!(back.grants.is_empty());
    }

    // spec: MEDULLA-IDENTITY-R760.15
    #[test]
    fn withdrawing_the_last_name_never_opens_the_node() {
        let to = |current: &ShareState, names: &[&str]| {
            share_transition(current, &grant(ShareScope::Tenant, names), &owner()).unwrap()
        };
        let two = to(&state(), &["usr:a", "usr:b"]);
        assert!(!two.open_to_tenant());
        let one = to(&two, &["usr:b"]);
        assert_eq!(one.grants, vec!["usr:b"]);
        let none = to(&one, &[]);
        let again = to(&none, &[]);
        assert_eq!(none, again);
        assert!(none.named && none.grants.is_empty() && !none.open_to_tenant());
        // Opening it to everybody takes a revoke first.
        let revoked = share_transition(&none, &revoke(), &owner()).unwrap();
        assert!(to(&revoked, &[]).open_to_tenant());
    }

    // spec: MEDULLA-IDENTITY-R023.13.2
    #[test]
    fn commons_promotion_is_the_nodes_own_scope_and_revoke_returns_it_private() {
        let promoted = share_transition(&state(), &commons(), &owner()).unwrap();
        assert_eq!(promoted.shared_scope, SCOPE_COMMONS);
        assert!(promoted.grants.is_empty());
        let revoked = share_transition(&promoted, &revoke(), &owner()).unwrap();
        assert_eq!(revoked.shared_scope, SCOPE_PRIVATE);
        // Narrowing a promotion to the tenant leaves the tenant scope.
        let narrowed =
            share_transition(&promoted, &grant(ShareScope::Tenant, &[]), &owner()).unwrap();
        assert_eq!(narrowed.shared_scope, SCOPE_ORG);
    }

    // spec: MEDULLA-IDENTITY-R023.13.2
    #[test]
    fn only_the_owner_or_an_admin_changes_a_scope() {
        let stranger = ShareActor {
            principal_id: "usr:other".to_string(),
            admin: false,
            delegation: None,
        };
        let refused = share_transition(&state(), &grant(ShareScope::Tenant, &[]), &stranger)
            .expect_err("a non-owner is refused");
        assert_eq!(refused, ShareRefusal::NotOwner);
        assert_eq!(refused.code(), "ACCESS_DENIED");
        let admin = ShareActor {
            principal_id: "usr:other".to_string(),
            admin: true,
            delegation: None,
        };
        assert!(share_transition(&state(), &grant(ShareScope::Tenant, &[]), &admin).is_ok());
        // A node nobody owns is changed by an admin only.
        let unowned = ShareState::private(NODE, None);
        assert!(share_transition(&unowned, &revoke(), &owner()).is_err());
        assert!(share_transition(&unowned, &revoke(), &admin).is_ok());
        // An operation on another node is refused.
        let other = ShareOp::Revoke(ShareRevoke::new("node-2".to_string()).unwrap());
        assert_eq!(
            share_transition(&state(), &other, &owner()),
            Err(ShareRefusal::NodeMismatch)
        );
    }

    // spec: MEDULLA-TYPED-PACKS-R805.3
    #[test]
    fn a_verified_product_delegate_changes_a_scope_and_names_its_reason() {
        let delegate = |delegation| ShareActor {
            principal_id: "usr:steward".to_string(),
            admin: false,
            delegation: Some(delegation),
        };
        let steward = delegate(ShareDelegation::ProductSteward {
            product: "orders".to_string(),
        });
        let shared = share_transition(&state(), &grant(ShareScope::Tenant, &["usr:a"]), &steward)
            .expect("a verified steward may share");
        assert_eq!(shared.grants, vec!["usr:a"]);
        assert_eq!(
            share_authority(&state(), &steward).map(|authority| authority.reason()),
            Some("product_steward:orders".to_string())
        );
        let owner = delegate(ShareDelegation::ProductOwner {
            product: "orders".to_string(),
        });
        assert_eq!(
            share_authority(&state(), &owner).map(|authority| authority.reason()),
            Some("product_owner:orders".to_string())
        );
        // Admin and node ownership stay first.
        let admin = ShareActor {
            admin: true,
            ..steward.clone()
        };
        assert_eq!(
            share_authority(&state(), &admin),
            Some(ShareAuthority::Admin)
        );
        let node_owner = ShareActor {
            principal_id: "usr:owner".to_string(),
            ..steward
        };
        assert_eq!(
            share_authority(&state(), &node_owner),
            Some(ShareAuthority::Owner)
        );
    }
}
