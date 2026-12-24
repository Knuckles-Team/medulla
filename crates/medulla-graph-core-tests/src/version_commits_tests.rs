//! White-box tests of `medulla_graph_core::graph::version_commits`.

use medulla_graph_core::graph::VersionCommitLog;

mod tests {
    use super::*;

    #[test]
    fn newest_record_at_or_before_the_version_answers() {
        let log = VersionCommitLog::default();
        log.record(3, 300);
        log.record(5, 500);
        log.record(5, 999);
        assert_eq!(log.committed_at_ms(2), None);
        assert_eq!(log.committed_at_ms(3), Some(300));
        assert_eq!(log.committed_at_ms(4), Some(300));
        assert_eq!(log.committed_at_ms(5), Some(500));
        assert_eq!(log.committed_at_ms(9), Some(500));
        log.reset();
        assert_eq!(log.committed_at_ms(9), None);
    }
}
