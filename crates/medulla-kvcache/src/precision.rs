//! Rendition precision of a KV-cache block (MEDULLA-DURABLE-KERNEL-R083.9.1).
//!
//! The shared block store keeps up to three renditions of one block: `raw`, `q8`
//! (per-group int8 with one fp16 scale per 64 values) and `k2v1-g128` (2-bit keys and
//! 1-bit values with one fp16 scale and zero point per 128 values, at most 1.75 bits per
//! value with scales). The engine stores renditions as opaque bytes and never decodes
//! them; this module only names them and derives the store key of each.

use crate::contract::KvTierError;

/// The closed set of rendition precisions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KvPrecision {
    /// The block as the connector produced it.
    Raw,
    /// Per-group int8, one fp16 scale per 64 values.
    Q8,
    /// 2-bit keys and 1-bit values, one fp16 scale and zero point per 128 values.
    K2v1G128,
}

impl KvPrecision {
    /// Every precision, in the order the consumer stores them.
    pub const ALL: [KvPrecision; 3] = [Self::Raw, Self::Q8, Self::K2v1G128];

    /// The wire token of this precision.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Raw => "raw",
            Self::Q8 => "q8",
            Self::K2v1G128 => "k2v1-g128",
        }
    }

    /// The precision a wire token names; any other token refuses
    /// [`KvTierError::PrecisionUnsupported`].
    pub fn parse(token: &str) -> Result<Self, KvTierError> {
        match token {
            "raw" => Ok(Self::Raw),
            "q8" => Ok(Self::Q8),
            "k2v1-g128" => Ok(Self::K2v1G128),
            _ => Err(KvTierError::PrecisionUnsupported),
        }
    }
}

/// The store key of the `precision` rendition of block `hash`: `hash` itself for
/// [`KvPrecision::Raw`], `"{hash}~{token}"` otherwise. A block hash never contains `~`.
pub fn rendition_key(hash: &str, precision: KvPrecision) -> String {
    match precision {
        KvPrecision::Raw => hash.to_string(),
        other => format!("{hash}~{}", other.as_str()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-DURABLE-KERNEL-R083.9.1
    #[test]
    fn tokens_round_trip_and_unknown_token_refuses() {
        for precision in KvPrecision::ALL {
            assert_eq!(KvPrecision::parse(precision.as_str()), Ok(precision));
        }
        for token in ["", "Q8", "q4", "k2v1", "raw ", "k2v1-g64"] {
            assert_eq!(
                KvPrecision::parse(token),
                Err(KvTierError::PrecisionUnsupported),
                "token {token:?}"
            );
        }
        assert_eq!(rendition_key("blk", KvPrecision::Raw), "blk");
        assert_eq!(rendition_key("blk", KvPrecision::Q8), "blk~q8");
        assert_eq!(rendition_key("blk", KvPrecision::K2v1G128), "blk~k2v1-g128");
        assert_eq!(
            KvTierError::PrecisionUnsupported.code(),
            "KV_PRECISION_UNSUPPORTED"
        );
        assert_eq!(KvTierError::PrecisionUnsupported.http_status(), 400);
    }
}
