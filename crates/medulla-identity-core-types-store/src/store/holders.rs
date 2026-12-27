//! Who holds a right or a role (MEDULLA-IDENTITY-R782).
//!
//! The roles that carry the right name the candidates, so a question reads their members and not
//! every principal. Whether a candidate holds it is judged by [`IdentityStore::resolve`], the
//! function a session is issued from.

use std::collections::{BTreeMap, BTreeSet};

use medulla_identity_core_types::identity::requests_admin::{HeldThing, HolderQuery, MAX_PAGE};
use medulla_identity_core_types::identity::scope::ScopeClassifier;
use medulla_identity_core_types::identity::views::{
    HolderPage, HolderSource, HolderView, HolderWay,
};

use super::IdentityStore;

/// The right that stands in for every other one but the identity rights.
const ADMINISTRATOR: &str = "kg:admin";
const IDENTITY_RIGHTS: &str = "identity:";

impl IdentityStore {
    /// One page of the active principals that hold what `query` names, in the order of their ids.
    pub(super) fn list_holders(
        &self,
        query: &HolderQuery,
        classifier: &dyn ScopeClassifier,
    ) -> HolderPage {
        let limit = query.page.limit.clamp(1, MAX_PAGE) as usize;
        let mut page = HolderPage {
            holders: Vec::new(),
            next: None,
        };
        for (principal_id, ways) in self.ways_to(&self.carriers(&query.of, classifier)) {
            if query
                .page
                .after
                .as_ref()
                .is_some_and(|after| principal_id <= after)
            {
                continue;
            }
            let Some(user) = self
                .users
                .get(principal_id)
                .filter(|u| u.status.is_active())
            else {
                continue;
            };
            let Ok(standing) = self.resolve(principal_id, classifier) else {
                continue;
            };
            let ways: BTreeSet<HolderWay> = ways
                .into_iter()
                .filter(|way| standing.roles.contains(&way.role))
                .collect();
            if ways.is_empty() {
                continue;
            }
            if page.holders.len() == limit {
                page.next = page.holders.last().map(|last| last.principal_id.clone());
                break;
            }
            page.holders.push(HolderView {
                principal_id: principal_id.clone(),
                username: user.username.clone(),
                display_name: user.display_name.clone(),
                kind: user.kind,
                ways,
            });
        }
        page
    }

    /// The roles that carry `of`, each with whether it does so as `kg:admin` only.
    fn carriers(&self, of: &HeldThing, classifier: &dyn ScopeClassifier) -> BTreeMap<String, bool> {
        let scope = match of {
            HeldThing::Role(role) => return BTreeMap::from([(role.clone(), false)]),
            HeldThing::Scope(scope) => scope,
        };
        if classifier.class_of(scope).is_none() {
            return BTreeMap::new();
        }
        let stands_in = !scope.starts_with(IDENTITY_RIGHTS);
        let carries = |role: &str| {
            let scopes = self.scopes_of(&BTreeSet::from([role.to_string()]), classifier);
            let administrator = stands_in && scopes.contains(ADMINISTRATOR);
            (scopes.contains(scope) || administrator).then(|| !scopes.contains(scope))
        };
        self.roles
            .keys()
            .filter_map(|role| Some((role.clone(), carries(role)?)))
            .collect()
    }

    /// Every principal that is given one of `roles`, with the ways.
    fn ways_to(&self, roles: &BTreeMap<String, bool>) -> BTreeMap<&String, BTreeSet<HolderWay>> {
        let mut found: BTreeMap<&String, BTreeSet<HolderWay>> = BTreeMap::new();
        let mut give = |principal, given: &BTreeSet<String>, from: HolderSource| {
            for (role, administrator) in roles.iter().filter(|(role, _)| given.contains(*role)) {
                found.entry(principal).or_default().insert(HolderWay {
                    role: role.clone(),
                    from: from.clone(),
                    administrator: *administrator,
                });
            }
        };
        for user in self.users.values() {
            give(&user.principal_id, &user.roles, HolderSource::Own);
        }
        for group in self.groups.values() {
            for member in group.members.keys() {
                give(
                    member,
                    &group.roles,
                    HolderSource::Group(group.group_id.clone()),
                );
            }
        }
        for (key, mapped) in &self.link_roles {
            if let Some(link) = self.links.get(key) {
                let from = HolderSource::Provider(link.idp_id.clone());
                give(&link.principal_id, mapped, from);
            }
        }
        found
    }
}
