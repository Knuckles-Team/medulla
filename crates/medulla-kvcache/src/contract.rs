//! `ModalityContract` retrofit for [`StoredBlock`] (CONCEPT:E4).
//!
//! Behind the crate's own opt-in `contract` feature (default OFF) — see
//! `medulla-modality`'s README for the retrofit-order rationale: "`medulla-kvcache` (a cache
//! leaf — `cdc_topic` is almost certainly `None`, `analytics_ops` empty)". This is the
//! one pilot in the retrofit set expected to need NO overrides beyond the 4 core
//! methods — `provenance`/`evidence`/`policy_labels`/`analytics_ops` all stay at their
//! trait defaults, exactly as the README anticipates: a WARM-tier compressed KV block
//! has no derivation history, no located-evidence concept, no embedded policy labels
//! and no analytics ops of its own beyond store/retrieve.
//!
//! `StoredBlock`/`Codec` only derive `serde::Serialize`/`Deserialize` under this same
//! `contract` feature (see `src/compress.rs`), so the base Pi-lean build (no
//! dependencies at all) is completely unaffected.

//! It also holds the KV-cache refusal enum ([`KvTierError`], MEDULLA-DURABLE-KERNEL-R083.8),
//! which every build carries: the codes are registered `ServerErrorCode` values and the
//! HTTP surface maps them to their status codes.

/// A refusal raised by the tier ladder (MEDULLA-DURABLE-KERNEL-R083.8). Closed: each
/// variant's [`code`](Self::code) is a registered `ServerErrorCode` wire token.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KvTierError {
    /// A demotion to the durable cold tier failed; the block stays in WARM.
    ColdWriteFailed,
    /// A paged-in block's content digest differs from its digest at first write;
    /// the block was dropped.
    BlockDigestMismatch,
    /// The precision token is not `raw`, `q8` or `k2v1-g128`
    /// (MEDULLA-DURABLE-KERNEL-R083.9.1).
    PrecisionUnsupported,
    /// The store holds no rendition of that precision for the hash.
    PrecisionUnavailable,
    /// A low-bit put arrived before the `q8` rendition of the same hash.
    PrecisionBaseMissing,
    /// An attention report does not parse or breaks a bound.
    AttentionReportInvalid,
    /// An attention report step is lower than the last step of its session.
    AttentionStepStale,
    /// A put would pass the per-session host-memory budget.
    SessionBudgetExceeded,
    /// A session or block was stored under another model revision.
    ModelVersionMismatch,
}

impl KvTierError {
    /// The registered wire code.
    pub const fn code(self) -> &'static str {
        match self {
            Self::ColdWriteFailed => "KV_COLD_WRITE_FAILED",
            Self::BlockDigestMismatch => "KV_BLOCK_DIGEST_MISMATCH",
            Self::PrecisionUnsupported => "KV_PRECISION_UNSUPPORTED",
            Self::PrecisionUnavailable => "KV_PRECISION_UNAVAILABLE",
            Self::PrecisionBaseMissing => "KV_PRECISION_BASE_MISSING",
            Self::AttentionReportInvalid => "KV_ATTENTION_REPORT_INVALID",
            Self::AttentionStepStale => "KV_ATTENTION_STEP_STALE",
            Self::SessionBudgetExceeded => "KV_SESSION_BUDGET_EXCEEDED",
            Self::ModelVersionMismatch => "KV_MODEL_VERSION_MISMATCH",
        }
    }

    /// The HTTP status the served `/kv/<hash>` routes answer with.
    pub const fn http_status(self) -> u16 {
        match self {
            Self::ColdWriteFailed => 507,
            Self::BlockDigestMismatch => 422,
            Self::PrecisionUnsupported | Self::AttentionReportInvalid => 400,
            Self::PrecisionUnavailable => 404,
            Self::PrecisionBaseMissing | Self::AttentionStepStale | Self::ModelVersionMismatch => {
                409
            }
            Self::SessionBudgetExceeded => 507,
        }
    }
}

impl std::fmt::Display for KvTierError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for KvTierError {}

#[cfg(feature = "contract")]
mod modality {
    use medulla_modality::{
        encode_staged, ConformanceTestable, IngestReport, ModalityContract, ModalitySelfTest,
        RowSetShape, StagedWrite, StorageStats, TckPoint,
    };

    use crate::compress::StoredBlock;

    impl ModalityContract for StoredBlock {
        fn storage_kind(&self) -> &'static str {
            "kvcache"
        }

        /// A cached KV block has no query-relative rank of its own — unranked, exactly
        /// like an unranked FILTER/TRAVERSE `RowSet` awaiting a RANK op.
        fn to_rowset(&self, id: &str) -> RowSetShape {
            RowSetShape::unranked(id)
        }

        fn txn_stage(&self, id: &str) -> StagedWrite {
            StagedWrite::put(id, encode_staged(self))
        }

        /// A cache leaf — not (yet) on the CDC/streaming surface, and unlikely ever to be
        /// (a demote/promote is an internal tiering move, not a durable write a downstream
        /// consumer would subscribe to).
        fn cdc_topic(&self) -> Option<&'static str> {
            None
        }

        // ── MEDULLA-P1-1 hooks — minimal TCK implementations. ──

        /// Batch ingest = round-trip through serialization.
        fn ingest_report(&self, id: &str) -> IngestReport {
            medulla_modality::staged_batch_ingest_report(self, id, "a cached block is not a stream")
        }

        /// Real storage stats: serialized size; element count is 1 (a single block).
        fn storage_stats(&self, id: &str) -> Option<StorageStats> {
            let staged = self.txn_stage(id);
            Some(StorageStats {
                logical_bytes: staged.payload.len() as u64,
                element_count: 1,
                has_secondary_index: false,
            })
        }

        /// Simulated crash-and-recover.
        fn recovery_selfcheck(&self, id: &str) -> ModalitySelfTest {
            medulla_modality::staged_recovery_selfcheck(self, id)
        }

        /// N/A: cache block durability is tiering-layer concern.
        fn backup_selfcheck(&self, _id: &str) -> ModalitySelfTest {
            ModalitySelfTest::NotApplicable(
                "a cached block is ephemeral; durability is maintained by the tiering layer",
            )
        }

        /// No CDC or policy.
        fn tck_not_applicable(&self, point: TckPoint) -> Option<&'static str> {
            match point {
                TckPoint::CdcDeleteRetentionGc => Some("cache blocks are ephemeral tiers"),
                TckPoint::TenantRowRegionPolicy => Some("policy at table layer"),
                _ => None,
            }
        }
    }

    impl ConformanceTestable for StoredBlock {
        fn conformance_sample() -> Self {
            StoredBlock::encode(b"hello world, this is a test block of bytes")
        }
    }

    medulla_modality::modality_conformance_tests!(StoredBlock);
}
