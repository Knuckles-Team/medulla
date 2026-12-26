//! Pack writes that share one durable commit answer as they would alone, and a killed process
//! leaves all of them or none (MEDULLA-TYPED-PACKS-R041.6).

use medulla_agent_types::agent_library::AgentLibraryMutationContext;
use medulla_catalog_types::connector_pack::PackImportResult;
use medulla_method_contract::contract::BoundedVec;
use medulla_mutation_types::mutation_scope::{DurabilityDomain, MutationSurface};
use medulla_protocol_types::mutation_batch::MutationOperation;
use medulla_protocol_types::protocol::Method;
use redb::ReadableTable;

use super::super::admitted::{
    PackOwnerWrite, PackWriteEffects, PackWriteIdentity, PackWriteJob, PackWriteStaged,
};
use crate::agent_library::AgentLibraryStore;

const TENANT: &str = "tenant-a";
const KILLED: &str = "MEDULLA_TEST_JOINED_KILL";
const SUBJECTS: [&str; 5] = ["pack-a", "pack-b", "pack-c", "pack-d", "pack-e"];

/// What the write of one job does.
#[derive(Clone, Copy, PartialEq)]
enum Does {
    Lands,
    /// Refuses after its first row is written.
    Refuses,
    /// Ends the process after its first row is written.
    Dies,
    /// Panics after its first row is written.
    Panics,
}

struct Job {
    context: AgentLibraryMutationContext,
    subject: &'static str,
    does: Does,
}

fn job(store: &AgentLibraryStore, subject: &'static str, nonce: u8, does: Does) -> Job {
    job_of(store, TENANT, subject, nonce, does)
}

fn job_of(
    store: &AgentLibraryStore,
    tenant: &str,
    subject: &'static str,
    nonce: u8,
    does: Does,
) -> Job {
    Job {
        context: crate::agent_fixtures::mutation_context(
            store,
            tenant,
            &format!("key-{subject}"),
            nonce,
            0,
            "connector-pack:import",
        ),
        subject,
        does,
    }
}

impl PackWriteJob<String> for Job {
    fn context(&self) -> &AgentLibraryMutationContext {
        &self.context
    }

    fn identity(&self) -> PackWriteIdentity<'_> {
        PackWriteIdentity {
            purpose: "connector-pack:import",
            kind: "connector-pack-import",
            slug: "connector-pack",
            subject: self.subject,
            revision: 0,
            discriminator: None,
            result_schema: "medulla.test.joined-write.v1",
            noun: "joined write",
        }
    }

    fn effects(&self) -> Result<PackWriteEffects, String> {
        Ok(PackWriteEffects {
            operations: vec![MutationOperation {
                ordinal: 0,
                surface: MutationSurface::Lifecycle,
                domain: DurabilityDomain::ControlPlane,
                method: Method::ApplyMutation {
                    event_type: "joined_write".to_string(),
                    query: self.subject.to_string(),
                    idempotency_key: None,
                },
            }],
            outbox: Vec::new(),
        })
    }

    fn apply(&self, rows: &PackOwnerWrite<'_>, _: &PackWriteStaged) -> Result<String, String> {
        for uri in ["first", "second"] {
            rows.open_table(medulla_storage::CONNECTOR_PACK_MEMBERS)?
                .insert(
                    (self.context.tenant_id.as_str(), self.subject, uri),
                    uri.as_bytes(),
                )
                .map_err(|error| error.to_string())?;
            match self.does {
                Does::Lands => {}
                Does::Refuses => return Err(format!("{} is refused", self.subject)),
                Does::Dies => std::process::abort(),
                Does::Panics => panic!("{} panics", self.subject),
            }
        }
        Ok(format!("{} landed", self.subject))
    }
}

/// The jobs in the order of `order`, each with what `does` says of it.
fn jobs(
    store: &AgentLibraryStore,
    order: &[usize],
    does: impl Fn(&str) -> Does,
) -> Vec<Box<dyn PackWriteJob<String>>> {
    order
        .iter()
        .map(|&at| {
            let subject = SUBJECTS[at];
            Box::new(job(store, subject, at as u8 + 1, does(subject))) as _
        })
        .collect()
}

/// The rows every write left, by subject and name.
fn rows(store: &AgentLibraryStore) -> Vec<(String, String)> {
    let read = store.read().unwrap();
    let members = read
        .open_owner_table(medulla_storage::CONNECTOR_PACK_MEMBERS)
        .unwrap();
    members
        .iter()
        .unwrap()
        .map(|row| {
            let (key, _) = row.unwrap();
            let (_, subject, uri) = key.value();
            (subject.to_string(), uri.to_string())
        })
        .collect()
}

fn whole(subjects: &[&str]) -> Vec<(String, String)> {
    subjects
        .iter()
        .flat_map(|subject| ["first", "second"].map(|uri| (subject.to_string(), uri.to_string())))
        .collect()
}

fn open(dir: &tempfile::TempDir) -> AgentLibraryStore {
    AgentLibraryStore::open(dir.path().to_str().unwrap()).unwrap()
}

// spec: MEDULLA-TYPED-PACKS-R041.6
#[test]
fn joined_writes_answer_the_same_in_every_order() {
    for order in [[0, 1, 2, 3, 4], [4, 3, 2, 1, 0], [2, 0, 4, 1, 3]] {
        let dir = tempfile::tempdir().unwrap();
        let store = open(&dir);
        let answers = store
            .commit_pack_writes_together(&jobs(&store, &order, |_| Does::Lands))
            .expect("one commit holds them all");
        let expected: Vec<String> = order
            .iter()
            .map(|&at| format!("{} landed", SUBJECTS[at]))
            .collect();
        assert_eq!(answers, expected);
        assert_eq!(rows(&store), whole(&SUBJECTS));
    }
}

// spec: MEDULLA-TYPED-PACKS-R041.6
#[test]
fn a_refused_write_takes_no_other_with_it() {
    for order in [[0, 1, 2, 3, 4], [4, 3, 2, 1, 0], [2, 0, 4, 1, 3]] {
        let dir = tempfile::tempdir().unwrap();
        let store = open(&dir);
        let refused = |subject: &str| match subject {
            "pack-c" => Does::Refuses,
            _ => Does::Lands,
        };
        let answers = store.commit_pack_writes(&jobs(&store, &order, refused));
        for (at, answer) in order.iter().zip(answers) {
            match SUBJECTS[*at] {
                "pack-c" => assert_eq!(answer.unwrap_err(), "pack-c is refused"),
                subject => assert_eq!(answer.unwrap(), format!("{subject} landed")),
            }
        }
        assert_eq!(
            rows(&store),
            whole(&["pack-a", "pack-b", "pack-d", "pack-e"])
        );
    }
}

// spec: MEDULLA-TYPED-PACKS-R041.6
#[test]
fn a_repeat_among_joined_writes_gets_its_recorded_answer() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let first = store.commit_pack_writes(&jobs(&store, &[1], |_| Does::Lands));
    assert_eq!(first, [Ok("pack-b landed".to_string())]);
    let mut writes = jobs(&store, &[0, 2], |_| Does::Lands);
    // The same operation under a new nonce; its rows must not be written again.
    writes.insert(1, Box::new(job(&store, "pack-b", 77, Does::Refuses)));
    let answers = store.commit_pack_writes(&writes);
    assert_eq!(
        answers,
        ["pack-a", "pack-b", "pack-c"].map(|subject| Ok(format!("{subject} landed")))
    );
    assert_eq!(rows(&store), whole(&["pack-a", "pack-b", "pack-c"]));
}

/// The child of the test below: it dies in the middle of a joined commit or right after it.
#[test]
fn joined_commit_killed_child() {
    let Ok(told) = std::env::var(KILLED) else {
        return;
    };
    let (when, dir) = told.split_once(':').unwrap();
    let store = AgentLibraryStore::open(dir).unwrap();
    let dies = |subject: &str| match (when, subject) {
        ("within", "pack-d") => Does::Dies,
        _ => Does::Lands,
    };
    let answers = store.commit_pack_writes(&jobs(&store, &[0, 1, 2, 3, 4], dies));
    assert!(answers.iter().all(Result::is_ok));
    std::process::abort();
}

// spec: MEDULLA-TYPED-PACKS-R041.6
#[test]
fn a_killed_joined_commit_leaves_all_or_nothing() {
    for (when, left) in [("within", &[][..]), ("answered", &SUBJECTS[..])] {
        let dir = tempfile::tempdir().unwrap();
        drop(open(&dir));
        let child = "connector_pack_rows::joined::tests::joined_commit_killed_child";
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", child])
            .env(KILLED, format!("{when}:{}", dir.path().display()))
            .status()
            .unwrap();
        assert!(!status.success(), "the child must die");
        let store = open(&dir);
        assert_eq!(rows(&store), whole(left), "killed {when}");
        // What was not committed can be sent again.
        let again = store.commit_pack_writes(&jobs(&store, &[0], |_| Does::Lands));
        if left.is_empty() {
            assert_eq!(again, [Ok("pack-a landed".to_string())]);
        }
    }
}

/// A job as the shared commit of imports takes it.
struct Import(Job);

impl PackWriteJob<PackImportResult> for Import {
    fn context(&self) -> &AgentLibraryMutationContext {
        &self.0.context
    }

    fn identity(&self) -> PackWriteIdentity<'_> {
        self.0.identity()
    }

    fn effects(&self) -> Result<PackWriteEffects, String> {
        self.0.effects()
    }

    fn apply(
        &self,
        rows: &PackOwnerWrite<'_>,
        staged: &PackWriteStaged,
    ) -> Result<PackImportResult, String> {
        self.0.apply(rows, staged)?;
        Ok(PackImportResult::Rejected {
            pack_digest: None,
            violations: BoundedVec::new(Vec::new())?,
            budget_exhausted: false,
            held: None,
        })
    }
}

/// The caller that commits panics. The imports it had taken are told to repeat, one that still
/// waited is committed by its own caller, and nobody waits for ever.
// spec: MEDULLA-TYPED-PACKS-R041.6
#[test]
fn a_commit_that_panics_leaves_no_import_without_an_answer() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let ended = std::thread::scope(|scope| {
        let held = store.hold_joined_imports();
        let callers: Vec<_> = [
            (TENANT, "pack-a", Does::Lands),
            (TENANT, "pack-b", Does::Panics),
            (TENANT, "pack-c", Does::Lands),
            ("tenant-b", "pack-d", Does::Lands),
        ]
        .into_iter()
        .zip(1..)
        .map(|((tenant, subject, does), nonce)| {
            let import = Import(job_of(&store, tenant, subject, nonce, does));
            let store = &store;
            let caller = scope.spawn(move || store.commit_joined_import(Box::new(import)));
            while held.waiting() < usize::from(nonce) {
                std::thread::yield_now();
            }
            caller
        })
        .collect();
        drop(held);
        callers
            .into_iter()
            .map(std::thread::ScopedJoinHandle::join)
            .collect::<Vec<_>>()
    });
    let taken = &ended[..3];
    assert_eq!(taken.iter().filter(|end| end.is_err()).count(), 1);
    for answer in taken.iter().filter_map(|end| end.as_ref().ok()) {
        let refused = answer.as_ref().unwrap_err();
        assert!(refused.contains("repeat the import"), "{refused}");
    }
    assert!(ended[3].as_ref().unwrap().is_ok());
    // The next import finds the turn free.
    let next = Import(job(&store, "pack-e", 9, Does::Lands));
    assert!(store.commit_joined_import(Box::new(next)).is_ok());
    assert_eq!(rows(&store).len(), 4);
}
