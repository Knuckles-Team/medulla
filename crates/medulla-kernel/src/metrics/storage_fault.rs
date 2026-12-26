//! The storage fault series (MEDULLA-DURABLE-KERNEL-R884.1).
//!
//! `medulla_storage_fault_latched{store}` is 1 for each store file that refuses every write since
//! an I/O error. The storage layer notes the file; each scrape reads the list.

#[cfg(feature = "metrics")]
use super::KernelMetrics;

#[cfg(feature = "metrics")]
impl KernelMetrics {
    /// Bring the series up to the stores the storage layer noted.
    pub(super) fn sync_storage_faults(&self) {
        for (store, _) in medulla_method_contract::storage_faults::storage_faults() {
            self.storage_fault_latched
                .with_label_values(&[&store])
                .set(1);
        }
    }
}

#[cfg(all(test, feature = "metrics"))]
mod tests {
    use super::*;

    // spec: MEDULLA-DURABLE-KERNEL-R884.1
    #[test]
    fn a_faulted_store_shows_in_the_metrics() {
        const SERIES: &str = "medulla_storage_fault_latched{store=\"metrics-fault.redb\"} 1";
        let metrics = KernelMetrics::new();
        assert!(!metrics.render().contains(SERIES));
        let path = std::path::Path::new("/data/metrics-fault.redb");
        medulla_method_contract::storage_faults::note_storage_fault(path);
        assert!(metrics.render().contains(SERIES));
    }
}
