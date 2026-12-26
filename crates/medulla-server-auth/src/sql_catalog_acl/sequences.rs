//! The sequences one served statement may draw from (MEDULLA-ENGINE-PARITY-R013.2).
//!
//! A served read runs over a projection, a throwaway copy of the caller's rows. A sequence
//! value handed out or set there would be lost with the copy, so `nextval` and `setval` go
//! to the tenant's own store, after the authorization an insert of that value needs.

use std::path::PathBuf;

use medulla_server_request_context::carrier::CarrierAuthority;
use medulla_table_store::tables::TableStore;
use medulla_tables::sequence::{SequenceSource, SEQUENCE_UNKNOWN};

use super::{open_authorized_table, require_source_authority, SqlPrivilege};

/// The tenant's sequences as `authority` may use them.
#[derive(Debug)]
pub(super) struct CallerSequences {
    pub(super) authority: CarrierAuthority,
    pub(super) persist_dir: PathBuf,
    pub(super) tenant: TableStore,
}

impl CallerSequences {
    /// Admit one use of `name`. The sequence of a serial column needs `INSERT` on its table;
    /// any other sequence is a catalog object only an administrator may use. A caller without
    /// that right learns nothing about whether the sequence exists.
    fn admit(&self, name: &str) -> Result<(), String> {
        require_source_authority()?;
        let admitted = match self.tenant.serial_sequence_table(name)? {
            Some(table) => open_authorized_table(
                &self.authority,
                &self.persist_dir,
                &table,
                SqlPrivilege::Insert,
            )
            .is_ok(),
            None => self.authority.is_admin(),
        };
        if admitted {
            Ok(())
        } else {
            Err(format!(
                "{SEQUENCE_UNKNOWN}: sequence `{name}` does not exist"
            ))
        }
    }
}

impl SequenceSource for CallerSequences {
    fn sequence_next(&self, name: &str) -> Result<i64, String> {
        self.admit(name)?;
        self.tenant.sequence_next(name)
    }

    fn sequence_set(&self, name: &str, value: i64) -> Result<i64, String> {
        self.admit(name)?;
        self.tenant.sequence_set(name, value)
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use crate::sql_tables::test_persist_dir;
    use medulla_server_request_identity::authority_context::VerifiedRequestContext;

    fn who(agent: &str) -> CarrierAuthority {
        CarrierAuthority::from_verified(&VerifiedRequestContext::verified_for_test_in_tenant(
            agent,
            "tenant-caller-sequences",
        ))
        .unwrap()
    }

    fn scalar(dir: &Path, who: &CarrierAuthority, sql: &str) -> Result<String, String> {
        let store = authorized_read_store(who, dir)?;
        let view = medulla_graph_core::graph::GraphView::default();
        medulla_sql::sql::exec_sql_typed_with_tables(&view, store.store(), sql)
            .map(|result| result.rows[0][0].to_string())
    }

    fn add(dir: &Path, who: &CarrierAuthority, note: &str) {
        open_authorized_table(who, dir, "tickets", SqlPrivilege::Insert)
            .unwrap()
            .insert(&["note".to_string()], &[vec![Value::from(note)]])
            .unwrap();
    }

    // spec: MEDULLA-ENGINE-PARITY-R013.2
    #[test]
    fn served_sequence_functions_use_the_tenants_sequence() {
        let dir = test_persist_dir();
        let alice = who("alice");
        let mut id = Column::new("id", ColumnType::BigInt, false, true);
        id.serial = true;
        let note = Column::new("note", ColumnType::Text, true, false);
        let schema = TableSchema::new("tickets", vec![id, note]);
        assert!(create_owned_table(&alice, &dir, &schema, false).unwrap());
        add(&dir, &alice, "first");
        assert_eq!(scalar(&dir, &alice, "SELECT id FROM tickets").unwrap(), "1");
        // The projection of the read above is resident; the refusal still sees every insert.
        add(&dir, &alice, "second");
        let rewind = scalar(&dir, &alice, "SELECT setval('tickets_id_seq', 1)").unwrap_err();
        assert!(rewind.contains("SEQUENCE_REWIND"), "{rewind}");
        // A value set over SQL moves the next insert, not a copy of the table.
        scalar(&dir, &alice, "SELECT setval('tickets_id_seq', 5000)").unwrap();
        add(&dir, &alice, "third");
        assert_eq!(
            scalar(&dir, &alice, "SELECT max(id) FROM tickets").unwrap(),
            "5001"
        );
        // Another agent without INSERT cannot use, or learn of, the sequence.
        let refused = scalar(&dir, &who("bob"), "SELECT nextval('tickets_id_seq')").unwrap_err();
        assert!(refused.contains("SEQUENCE_UNKNOWN"), "{refused}");
    }
}
