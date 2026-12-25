//! Offline conversion of an anonymous store to local accounts (MEDULLA-IDENTITY-R003.7).
//!
//! The served mode transition refuses a move out of `none` (`MODE_TRANSITION_FORBIDDEN`), so
//! this command is the only way out. It works against a stopped engine's data directory and
//! touches only the policy store `rbac.redb` and the anonymous marker file; every graph,
//! blob and index store is kept. Its three steps are resumable: a crash between steps leaves
//! the marker in place, so authenticated startup still refuses the store and a rerun finishes
//! the steps that remain.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use medulla_isolation::isolation::IsolationLayer;
use medulla_server_identity::dispatch::identity_store::stamp::stamp_initialize;
use {
    medulla_identity_core_types::identity::AuthMode,
    medulla_identity_core_types::identity::ConfigOp,
    medulla_identity_core_types::identity::IdentityActor,
    medulla_identity_core_types::identity::IdentityOp,
    medulla_identity_core_types::identity::IdentityRefusal,
    medulla_identity_core_types::identity::IdentityStamp,
    medulla_identity_core_types::identity::InitializeRequest,
    medulla_identity_core_types::identity::Secret,
    medulla_identity_core_types::identity::DEFAULT_PASSWORD_MIN_CHARS,
};

use crate::server_startup::{ANONYMOUS_AGENT_ID, ANONYMOUS_MARKER_BYTES, ANONYMOUS_MARKER_FILE};

/// The refusal when `--confirm` is absent.
pub const IDENTITY_MODE_NOT_CONFIRMED: &str = "IDENTITY_MODE_NOT_CONFIRMED";
/// The refusal when the store does not hold the anonymous marker.
pub const IDENTITY_MODE_NOT_ANONYMOUS: &str = "IDENTITY_MODE_NOT_ANONYMOUS";

/// The refusal when the rows of the local person could not be counted.
pub const IDENTITY_MODE_ROWS_UNREADABLE: &str = "IDENTITY_MODE_ROWS_UNREADABLE";

/// The tenant of a request without sign-in.
const LOCAL_TENANT: &str = "local";

/// What an operator has to know before the conversion and has to do after it.
const NEXT_STEPS: &str = "  there is no way back: a converted store never starts without sign-in again, so keep a copy of the
  stopped data directory if you may need it
  next, start the engine with sign-in, and before the host service starts make its process identity
  the System identity of the engine, with the Identity operation
    {\"family\": \"config\", \"op\": \"repair_system_identity\", \"request\": {\"id\": \"<process identity>\"}}
  the first administrator may do it (usr:bootstrap, with the scope identity:admin in the token)
";

/// What one `identity-mode set` run did.
#[derive(Debug, serde::Serialize)]
pub struct IdentityModeReport {
    /// The verb that ran.
    pub verb: &'static str,
    /// The steps that completed, in order.
    pub steps: Vec<&'static str>,
    /// The rows of each graph that stay private to the local person; absent when the command
    /// refused before it counted them.
    pub private_rows: Option<BTreeMap<String, u64>>,
    /// Why the command refused, when it did.
    pub error: Option<String>,
    /// The process exit status: 0 done, 1 refused.
    pub exit_code: i32,
}

impl IdentityModeReport {
    /// One line per completed step, then the report as a single JSON object on the last line.
    pub fn render(&self) -> String {
        let mut out = format!("identity-mode {}\n", self.verb);
        for step in &self.steps {
            out.push_str(&format!("  {step}\n"));
        }
        if let Some(private) = &self.private_rows {
            out.push_str(&private_rows_notice(private));
            out.push_str(NEXT_STEPS);
        }
        if let Some(error) = &self.error {
            out.push_str(&format!("  refused: {error}\n"));
        }
        out.push_str(&serde_json::to_string(self).expect("an identity-mode report is plain JSON"));
        out.push('\n');
        out
    }
}

fn private_rows_notice(private: &BTreeMap<String, u64>) -> String {
    let rows: u64 = private.values().sum();
    let mut out = format!(
        "  {rows} graph rows of the local person stay private: no person who signs in reads them, an\n  \
         administrator included. The System identity reads them and can write `_owner_id` or share a\n  \
         row, one row at a time. SQL tables, files, key-value entries and series are not counted\n"
    );
    for (graph, rows) in private {
        out.push_str(&format!("    {graph}: {rows}\n"));
    }
    out
}

/// Convert the anonymous store under `data_dir` to local accounts with one bootstrap
/// administrator. Refuses with the lock error when an engine runs, and
/// `IDENTITY_MODE_NOT_ANONYMOUS` unless the marker file is a regular file holding exactly the
/// marker bytes. Without `confirm` it counts the rows that stay private, says what comes next
/// and refuses `IDENTITY_MODE_NOT_CONFIRMED`; the store is as before.
pub fn set_local(
    data_dir: &Path,
    admin_username: &str,
    admin_password: Secret,
    confirm: bool,
) -> IdentityModeReport {
    let mut report = IdentityModeReport {
        verb: "set",
        steps: Vec::new(),
        private_rows: None,
        error: None,
        exit_code: 0,
    };
    if let Err(error) = convert(
        data_dir,
        admin_username,
        admin_password,
        confirm,
        &mut report,
    ) {
        report.error = Some(error);
        report.exit_code = 1;
    }
    report
}

fn convert(
    data_dir: &Path,
    admin_username: &str,
    admin_password: Secret,
    confirm: bool,
    report: &mut IdentityModeReport,
) -> Result<(), String> {
    let dir = data_dir
        .to_str()
        .ok_or_else(|| "the data directory path is not UTF-8".to_string())?;
    let _lock = medulla_core_lifecycle::persist_lock::acquire(dir)?;
    let marker = data_dir.join(ANONYMOUS_MARKER_FILE);
    let anonymous = std::fs::symlink_metadata(&marker)
        .map(|meta| meta.file_type().is_file())
        .unwrap_or(false)
        && std::fs::read(&marker).is_ok_and(|bytes| bytes == ANONYMOUS_MARKER_BYTES);
    if !anonymous {
        return Err(format!(
            "{IDENTITY_MODE_NOT_ANONYMOUS}: {dir} does not hold the anonymous store marker"
        ));
    }
    let private =
        medulla_persistence_ops::private_rows::count(data_dir, ANONYMOUS_AGENT_ID, LOCAL_TENANT)
            .map_err(|error| format!("{IDENTITY_MODE_ROWS_UNREADABLE}: {error}"))?;
    report.private_rows = Some(private);
    if !confirm {
        return Err(format!(
            "{IDENTITY_MODE_NOT_CONFIRMED}: pass --confirm to convert the store to local accounts"
        ));
    }
    let steps = &mut report.steps;
    let authority = medulla_kernel::store_authority::process_authority();
    let mut isolation = IsolationLayer::with_persist_dir(
        data_dir,
        authority.as_ref(),
        authority.principal(),
        &authority.proof(),
    )
    .map_err(|error| format!("could not open the policy store: {error}"))?;

    match isolation
        .rbac()
        .identity_store()
        .config()
        .map(|config| config.mode)
    {
        None => {
            initialize_local(&mut isolation, admin_username, admin_password)?;
            steps.push("initialize_identity_store");
        }
        // An earlier run was cut off after its first step: its administrator and its password hold.
        Some(AuthMode::Local) => steps.push("keep_the_administrator_of_the_run_that_was_cut_off"),
        Some(_) => return Err(IdentityRefusal::AlreadyInitialized.to_string()),
    }
    isolation.try_unregister_agent(ANONYMOUS_AGENT_ID)?;
    steps.push("unregister_anonymous_agent");
    std::fs::remove_file(&marker)
        .map_err(|error| format!("could not remove the marker: {error}"))?;
    medulla_direct_state::durable_directory::sync_directory(data_dir)
        .map_err(|error| format!("could not sync the data directory: {error}"))?;
    steps.push("remove_marker");
    Ok(())
}

/// Seed the identity store in `Local` mode with the bootstrap administrator, hashing the
/// password through the same stamp the served `Initialize` uses.
fn initialize_local(
    isolation: &mut IsolationLayer,
    admin_username: &str,
    admin_password: Secret,
) -> Result<(), String> {
    let mut request = InitializeRequest {
        mode: AuthMode::Local,
        admin_username: Some(admin_username.to_string()),
        admin_password,
    };
    // The person the store is taken from sets up the accounts: `anonymous` is its System identity.
    let mut stamp = IdentityStamp::for_actor(IdentityActor {
        principal_id: ANONYMOUS_AGENT_ID.to_string(),
        delegated: false,
        scopes: BTreeSet::from(["identity:admin".to_string()]),
    });
    stamp_initialize(&mut request, &mut stamp, DEFAULT_PASSWORD_MIN_CHARS)
        .map_err(|refusal| refusal.to_string())?;
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64);
    isolation
        .try_apply_identity_offline(
            &IdentityOp::Config(ConfigOp::Initialize { request }),
            &stamp,
            now_ms,
            &medulla_capabilities::scopes::ScopeRegistry,
        )
        .map(|_| ())
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_identity_core_types::acl::{AgentIdentity, AgentRole};

    fn policy(dir: &Path) -> IsolationLayer {
        let authority = medulla_kernel::store_authority::process_authority();
        let (verifier, principal) = (authority.as_ref(), authority.principal());
        IsolationLayer::with_persist_dir(dir, verifier, principal, &authority.proof()).unwrap()
    }

    fn password() -> Secret {
        Secret::new("a long enough first password".to_string())
    }

    /// A run that ends between two of its steps leaves the old state: no start with sign-in opens
    /// the store, and the next run finishes it.
    // spec: MEDULLA-IDENTITY-R003.7
    #[test]
    fn a_run_that_was_cut_off_leaves_the_store_unconverted_and_is_run_again() {
        for done in 0..=2 {
            let directory = medulla_direct_state::direct_state::private_local_tempdir();
            let dir = directory.path();
            let path = dir.to_str().unwrap();
            crate::server_startup::prepare_auth_store("none", path).unwrap();
            let mut layer = policy(dir);
            layer
                .try_register_agent(AgentIdentity {
                    agent_id: ANONYMOUS_AGENT_ID.into(),
                    role: AgentRole::System,
                    teams: Vec::new(),
                    roles: Vec::new(),
                })
                .unwrap();
            if done >= 1 {
                initialize_local(&mut layer, "admin", password()).unwrap();
            }
            if done >= 2 {
                layer.try_unregister_agent(ANONYMOUS_AGENT_ID).unwrap();
            }
            drop(layer);
            let refused = crate::server_startup::prepare_auth_store("authenticated", path);
            let text = refused.unwrap_err().to_string();
            assert!(
                text.starts_with("store authentication mode conflict"),
                "{text}"
            );
            crate::server_startup::prepare_auth_store("none", path).unwrap();

            let report = set_local(dir, "admin", password(), true);
            assert_eq!(report.error, None, "after {done} steps");
            let first = report.steps.first().copied();
            let kept = Some("keep_the_administrator_of_the_run_that_was_cut_off");
            assert_eq!(first == kept, done >= 1, "after {done} steps");
            crate::server_startup::prepare_auth_store("authenticated", path).unwrap();
            let refused = crate::server_startup::prepare_auth_store("none", path);
            let text = refused.unwrap_err().to_string();
            assert!(
                text.starts_with("anonymous mode refuses an existing"),
                "{text}"
            );
            let layer = policy(dir);
            assert!(!layer.is_registered(ANONYMOUS_AGENT_ID));
            let config = layer.rbac().identity_store().config().unwrap();
            assert_eq!(config.mode, AuthMode::Local);
            let trail = layer.rbac().identity_store().audit_trail();
            let set_up = trail.entries().next().unwrap();
            assert_eq!(set_up.detail, "admitted_by=offline_command");
        }
    }
}
