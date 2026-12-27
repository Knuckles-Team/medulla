//! White-box tests of `medulla_core::memory_snapshot`.

use medulla_core::memory_snapshot::*;
use medulla_graph_core::graph::GraphCore;
use medulla_mutation_types::memory_sync::{revision_node_id, DocId, DocKey, MemorySnapshotHead};
use medulla_types_contract::contract::Digest256;

mod retention_tests {
    use super::*;
    use medulla_mutation_types::memory_sync::{RequestId, SnapshotProvenance};

    fn put_revision(
        core: &GraphCore,
        doc: &DocKey,
        revision: u64,
        committed_at_ms: u64,
        head: bool,
    ) {
        let content = format!("content-{revision}");
        let row = RevisionRow {
            label: REVISION_LABEL.to_string(),
            head: MemorySnapshotHead {
                owner: "a".into(),
                doc_id: DocId::new("notes/a.md").unwrap(),
                revision,
                parent_revision: revision.checked_sub(1).filter(|p| *p > 0),
                content_digest: Digest256::sha256(content.as_bytes()),
                content_len: content.len() as u32,
                graph_incarnation: "g".into(),
                provenance: SnapshotProvenance {
                    actor: "a".into(),
                    policy_digest: Digest256::sha256(b"p"),
                    request_id: RequestId::new(format!("r{revision}")).unwrap(),
                },
                retain_until_ms: None,
                doc_kind: Default::default(),
            },
            content,
            committed_at_ms: Some(committed_at_ms),
        };
        core.add_node(revision_node_id(doc, revision), encode_row(&row));
        if head {
            core.add_node(head_node_id(doc), encode_row(&row));
        }
    }

    // spec: MEDULLA-DURABLE-KERNEL-R085.4
    #[test]
    fn revision_and_candidate_holders_never_share_an_id() {
        let doc = DocKey::new("a", &DocId::new("notes/a.md").unwrap());
        assert_eq!(
            SnapshotSlot::Revision(2).holder_id(&doc),
            format!("memory_snapshot:{}@2", doc.row_part())
        );
        assert_eq!(
            SnapshotSlot::Candidate(2).holder_id(&doc),
            format!("memory_snapshot:{}@c2", doc.row_part())
        );
    }

    // spec: MEDULLA-DURABLE-KERNEL-R085.7
    #[test]
    fn a_superseded_revision_releases_after_the_superseding_commit_plus_retention() {
        let core = GraphCore::new();
        let doc = DocKey::new("a", &DocId::new("notes/a.md").unwrap());
        put_revision(&core, &doc, 1, 1_000, false);
        put_revision(&core, &doc, 2, 5_000, true);
        let retention_s = 10;
        // Revision 1 was superseded at 5_000: the deadline is 15_000.
        let before = retention_plan(&core, &doc, 14_999, retention_s, 64);
        assert!(before.released.is_empty());
        assert_eq!(before.held.len(), 2);
        let after = retention_plan(&core, &doc, 15_000, retention_s, 64);
        assert_eq!(after.released.len(), 1);
        assert_eq!(after.released[0].0, SnapshotSlot::Revision(1));
        // The head never releases on a deadline.
        assert_eq!(
            after.held,
            vec![(SnapshotSlot::Revision(2), "content-2".to_string())]
        );
    }

    // spec: MEDULLA-DURABLE-KERNEL-R085.12
    #[test]
    fn a_row_without_a_commit_time_is_read_and_its_history_is_kept() {
        let core = GraphCore::new();
        let doc = DocKey::new("a", &DocId::new("notes/a.md").unwrap());
        put_revision(&core, &doc, 1, 1_000, false);
        put_revision(&core, &doc, 2, 5_000, true);
        for id in [
            revision_node_id(&doc, 1),
            revision_node_id(&doc, 2),
            head_node_id(&doc),
        ] {
            let bytes = core.get_node_properties(&id).unwrap();
            let mut row: serde_json::Value = rmp_serde::from_slice(&bytes).unwrap();
            row.as_object_mut().unwrap().remove("committed_at_ms");
            core.add_node(id, encode_row(&row));
        }
        assert_eq!(load_head(&core, &doc).unwrap().revision, 2);
        let plan = retention_plan(&core, &doc, u64::MAX, 10, 64);
        assert!(plan.released.is_empty());
        assert_eq!(plan.held.len(), 2);
    }
}
