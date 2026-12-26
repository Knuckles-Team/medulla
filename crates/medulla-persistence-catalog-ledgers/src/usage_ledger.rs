//! The per-tenant usage ledger store (MEDULLA-DECISION-ENGINE-R801.2/.4/.5).
//!
//! Records, day-bucket increments, audit lines and price entries live in the
//! tenant-scoped Agent Library control owner beside the decision artifacts,
//! under four key families: `usage:<tenant>/<recorded_at_ms>/<seq>`,
//! `usage-bucket:<tenant>/<model_key>/<day>`,
//! `usage-audit:<tenant>/<appended_at_ms>/<seq>` and
//! `price:<tenant>/<model_key>/<valid_from_ms>`. An append writes the records,
//! the bucket increments and one audit line in a single write transaction;
//! every refusal returns before the transaction opens. Cost is never stored:
//! it is derived at read time from the price entries.

use std::collections::BTreeMap;

use medulla_decision_types::decision::usage as codes;
use medulla_method_contract::refusal_code::RefusalCode;
use medulla_query_types::solve_scalar::digest_text;
use medulla_server_request_context::knob_config::knobs;
use medulla_storage::DECISION_ARTIFACTS;
use redb::ReadableTable;
use serde::{Deserialize, Serialize};
use {
    medulla_decision_policy_types::usage::DayRollup,
    medulla_decision_policy_types::usage::PriceCatalog,
    medulla_decision_policy_types::usage::PriceEntry,
    medulla_decision_policy_types::usage::UsageGroupBy,
    medulla_decision_policy_types::usage::UsageGroupRollup,
    medulla_decision_policy_types::usage::UsageOutcome,
    medulla_decision_policy_types::usage::UsageRecord,
    medulla_decision_policy_types::usage::USAGE_REASONING_INVALID,
};

use medulla_persistence_records::agent_library::AgentLibraryStore;

/// Milliseconds in one day bucket.
pub const DAY_MS: u64 = 86_400_000;

/// Rows read per page when a family is scanned.
const SCAN_PAGE: usize = 5_000;

/// Records returned by one served usage read page (MEDULLA-DECISION-ENGINE-R801.7).
pub const USAGE_READ_PAGE: usize = 1000;

/// Domain of the batch digest.
const BATCH_DIGEST_DOMAIN: &str = "usage-batch";

/// Why the ledger refused a request. Every refusal precedes any write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UsageRefusal {
    /// A record `tenant` differs from the verified tenant.
    UnknownTenant,
    /// A wire count is negative.
    NegativeCount,
    /// `tokens_cached` exceeds `tokens_in`.
    CachedExceedsInput,
    /// The batch exceeds `usage.max_batch`.
    BatchTooLarge,
    /// A `content_digest` is not 64 lowercase hex characters.
    BadDigest,
    /// The reasoning part does not fit the call.
    ReasoningInvalid,
    /// A read cursor is malformed or names a key outside the tenant.
    BadCursor,
    /// A new price starts at or before the latest entry of its key with other prices.
    PriceWindowOverlap,
    /// The store failed; nothing was written.
    Store(String),
}

impl UsageRefusal {
    /// The stable, registered refusal code.
    pub fn code(&self) -> RefusalCode {
        match self {
            Self::UnknownTenant => codes::USAGE_UNKNOWN_TENANT,
            Self::NegativeCount => codes::USAGE_NEGATIVE_COUNT,
            Self::CachedExceedsInput => codes::USAGE_CACHED_EXCEEDS_INPUT,
            Self::BatchTooLarge => codes::USAGE_BATCH_TOO_LARGE,
            Self::BadDigest => codes::USAGE_BAD_DIGEST,
            Self::ReasoningInvalid => codes::USAGE_REASONING_INVALID,
            Self::BadCursor => codes::USAGE_BAD_CURSOR,
            Self::PriceWindowOverlap => codes::PRICE_WINDOW_OVERLAP,
            Self::Store(_) => codes::USAGE_STORE_FAILED,
        }
    }
}

impl std::fmt::Display for UsageRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Store(detail) => write!(f, "{}: {detail}", self.code().as_str()),
            _ => f.write_str(self.code().as_str()),
        }
    }
}

impl From<String> for UsageRefusal {
    fn from(detail: String) -> Self {
        Self::Store(detail)
    }
}

/// Convert a signed wire count; a negative count is `USAGE_NEGATIVE_COUNT`.
pub fn require_non_negative(value: i64) -> Result<u64, UsageRefusal> {
    u64::try_from(value).map_err(|_| UsageRefusal::NegativeCount)
}

/// The evidence one append leaves: a digest of the canonical records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageAuditLine {
    /// The tenant the batch was appended under.
    pub tenant: String,
    /// The verified principal that appended it.
    pub principal: String,
    /// SHA-256 digest of the canonical records, in order. No content.
    pub batch_digest: String,
    /// How many records the batch held.
    pub record_count: u64,
    /// When the batch was appended.
    pub appended_at_ms: u64,
}

/// What an append returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppendReceipt {
    /// Records written.
    pub appended: usize,
    /// The digest recorded in the audit line.
    pub batch_digest: String,
}

/// Sums of one `(model_key, day)` bucket, incremented by every append.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct DayBucket {
    calls: u64,
    tokens_in: u64,
    tokens_out: u64,
    tokens_cached: u64,
    errors: u64,
}

/// A rollup and how many ledger rows it read to produce it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rollup {
    /// Day buckets in `(model_key, day)` order.
    pub days: Vec<DayRollup>,
    /// Rows visited; buckets only, never records.
    pub rows_read: usize,
}

/// One run seen by the run-adjustment family.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOutcome {
    /// The run.
    pub run_id: String,
    /// True when any record of the run has outcome `error`.
    pub errored: bool,
}

/// One run folded into the observation the run-adjustment family reads
/// (MEDULLA-DECISION-ENGINE-R158.7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunWindow {
    /// The run.
    pub run_id: String,
    /// True when any record of the run has outcome `error`.
    pub errored: bool,
    /// When the run's newest record was recorded.
    pub newest_at_ms: u64,
    /// The summed latency of the run's calls, in milliseconds.
    pub latency_ms: u64,
    /// The run's cost in micro-units; `None` when a record has no price.
    pub cost_micro: Option<u64>,
}

fn record_prefix(tenant: &str) -> String {
    format!("usage:{tenant}/")
}

fn record_key(tenant: &str, recorded_at_ms: u64, seq: usize) -> String {
    format!("usage:{tenant}/{recorded_at_ms:020}/{seq:010}")
}

fn bucket_prefix(tenant: &str) -> String {
    format!("usage-bucket:{tenant}/")
}

fn bucket_key(tenant: &str, model_key: &str, day: u64) -> String {
    format!("usage-bucket:{tenant}/{model_key}/{day:010}")
}

fn watermark_prefix(tenant: &str) -> String {
    format!("usage-mark:{tenant}/")
}

fn watermark_key(tenant: &str) -> String {
    format!("usage-mark:{tenant}/watermark")
}

fn audit_key(tenant: &str, appended_at_ms: u64, seq: usize) -> String {
    format!("usage-audit:{tenant}/{appended_at_ms:020}/{seq:010}")
}

fn price_prefix(tenant: &str, model_key: &str) -> String {
    format!("price:{tenant}/{model_key}/")
}

fn price_key(tenant: &str, model_key: &str, valid_from_ms: u64) -> String {
    format!("price:{tenant}/{model_key}/{valid_from_ms:020}")
}

/// Trim, ASCII-lowercase and map through `catalog.aliases`; an unmapped name
/// stays normalized.
pub fn normalize_model_key(catalog: &PriceCatalog, raw: &str) -> String {
    let normalized = raw.trim().to_ascii_lowercase();
    match catalog.aliases.get(&normalized) {
        Some(canonical) => canonical.clone(),
        None => normalized,
    }
}

/// The price in force for `model_key` at `at_ms`: the entry with the greatest
/// `valid_from_ms` at or below it.
fn price_at<'a>(catalog: &'a PriceCatalog, model_key: &str, at_ms: u64) -> Option<&'a PriceEntry> {
    catalog
        .entries
        .iter()
        .filter(|entry| entry.model_key == model_key && entry.valid_from_ms <= at_ms)
        .max_by_key(|entry| entry.valid_from_ms)
}

fn cost_of(price: &PriceEntry, tokens_in: u64, tokens_cached: u64, tokens_out: u64) -> Option<u64> {
    let billed_in = u128::from(tokens_in.saturating_sub(tokens_cached));
    let total = billed_in * u128::from(price.in_per_mtok_micro)
        + u128::from(tokens_cached) * u128::from(price.cached_per_mtok_micro)
        + u128::from(tokens_out) * u128::from(price.out_per_mtok_micro);
    u64::try_from(total / 1_000_000).ok()
}

/// Derived cost of one record in micro-units, or `None` when no price applies.
pub fn cost_micro(record: &UsageRecord, catalog: &PriceCatalog) -> Option<u64> {
    let key = normalize_model_key(catalog, &record.model_key);
    let price = price_at(catalog, &key, record.recorded_at_ms)?;
    cost_of(
        price,
        record.tokens_in,
        record.tokens_cached,
        record.tokens_out,
    )
}

/// The cost of one record and the currency of the price that produced it.
fn priced(record: &UsageRecord, catalog: &PriceCatalog) -> Option<(u64, String)> {
    let key = normalize_model_key(catalog, &record.model_key);
    let price = price_at(catalog, &key, record.recorded_at_ms)?;
    let cost = cost_of(
        price,
        record.tokens_in,
        record.tokens_cached,
        record.tokens_out,
    )?;
    Some((cost, price.currency.clone()))
}

/// Running sums of one group of a grouped rollup.
struct GroupAcc {
    calls: u64,
    tokens_in: u64,
    tokens_out: u64,
    tokens_cached: u64,
    errors: u64,
    cost: u64,
    /// False once a call has no price, a cost overflows or two currencies meet.
    cost_known: bool,
    currency: Option<String>,
    latencies: Vec<u64>,
}

impl Default for GroupAcc {
    /// An empty group: no calls yet, and the cost is known until a call breaks it.
    fn default() -> Self {
        Self {
            calls: 0,
            tokens_in: 0,
            tokens_out: 0,
            tokens_cached: 0,
            errors: 0,
            cost: 0,
            cost_known: true,
            currency: None,
            latencies: Vec::new(),
        }
    }
}

impl GroupAcc {
    fn add(&mut self, record: &UsageRecord, priced: Option<(u64, String)>) {
        self.calls += 1;
        self.tokens_in += record.tokens_in;
        self.tokens_out += record.tokens_out;
        self.tokens_cached += record.tokens_cached;
        if record.outcome == UsageOutcome::Error {
            self.errors += 1;
        }
        self.latencies.push(record.latency_ms);
        match priced {
            Some((cost, currency)) if self.cost_known => {
                if self.calls > 1 && self.currency.as_deref().unwrap_or("") != currency {
                    self.cost_known = false;
                } else {
                    self.currency.get_or_insert(currency);
                    match self.cost.checked_add(cost) {
                        Some(total) => self.cost = total,
                        None => self.cost_known = false,
                    }
                }
            }
            _ => self.cost_known = false,
        }
    }

    fn finish(mut self, key: String) -> UsageGroupRollup {
        self.latencies.sort_unstable();
        // Nearest rank: the ceil(0.95 * n)-th smallest sample.
        let rank = (self.latencies.len() * 95).div_ceil(100).max(1);
        let latency_p95_ms = self.latencies.get(rank - 1).copied().unwrap_or(0);
        let (cost_micro, currency) = if self.cost_known {
            (
                Some(self.cost),
                self.currency.filter(|currency| !currency.is_empty()),
            )
        } else {
            (None, None)
        };
        UsageGroupRollup {
            key,
            calls: self.calls,
            tokens_in: self.tokens_in,
            tokens_out: self.tokens_out,
            tokens_cached: self.tokens_cached,
            errors: self.errors,
            cost_micro,
            currency,
            latency_p95_ms,
        }
    }
}

fn validate_batch(tenant: &str, records: &[UsageRecord]) -> Result<(), UsageRefusal> {
    let max_batch = usize::try_from(knobs().usage_max_batch).unwrap_or(usize::MAX);
    if records.len() > max_batch {
        return Err(UsageRefusal::BatchTooLarge);
    }
    for record in records {
        if record.tenant != tenant {
            return Err(UsageRefusal::UnknownTenant);
        }
        if record.tokens_cached > record.tokens_in {
            return Err(UsageRefusal::CachedExceedsInput);
        }
        record.validate().map_err(|code| match code {
            USAGE_REASONING_INVALID => UsageRefusal::ReasoningInvalid,
            _ => UsageRefusal::BadDigest,
        })?;
    }
    Ok(())
}

fn store<E: ToString>(error: E) -> String {
    error.to_string()
}

fn decode<T: for<'de> Deserialize<'de>>(bytes: &[u8]) -> Result<T, UsageRefusal> {
    serde_json::from_slice(bytes).map_err(|error| UsageRefusal::Store(error.to_string()))
}

fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>, UsageRefusal> {
    serde_json::to_vec(value).map_err(|error| UsageRefusal::Store(error.to_string()))
}

/// The usage ledger and price table of a tenant, over the Agent Library store.
pub trait UsageLedgerExt {
    /// Append `records` for `tenant` in one write transaction: the records,
    /// their day-bucket increments and one audit line. Any refusal aborts the
    /// whole batch before a write opens.
    fn append_usage(
        &self,
        tenant: &str,
        principal: &str,
        catalog: &PriceCatalog,
        records: &[UsageRecord],
        appended_at_ms: u64,
    ) -> Result<AppendReceipt, UsageRefusal>;

    /// Write one price entry; see [`Self::put_prices`].
    fn put_price(&self, tenant: &str, entry: &PriceEntry) -> Result<(), UsageRefusal>;

    /// Write a catalog's price entries as one revision, in one ledger
    /// transaction: either every entry is stored or none is. An identical
    /// entry is an idempotent no-op; a different entry at or below the latest
    /// `valid_from_ms` of its key is `PRICE_WINDOW_OVERLAP`.
    fn put_prices(&self, tenant: &str, entries: &[PriceEntry]) -> Result<(), UsageRefusal>;

    /// Every price entry of `tenant` for every model, in key order.
    fn price_entries(&self, tenant: &str) -> Result<Vec<PriceEntry>, UsageRefusal>;

    /// One page of `tenant`'s records recorded in `[from_ms, to_ms]`
    /// (MEDULLA-DECISION-ENGINE-R801.7), in key order, starting after the
    /// cursor key when one is given. `model_key`, when given, keeps records
    /// whose stored key equals the normalized name over the tenant's catalog.
    /// `next_cursor` is the lowercase hex of the last returned key, present
    /// only when a full page was returned. A cursor that is not hex, not
    /// UTF-8 or outside `usage:<tenant>/` refuses before any read.
    fn usage_records(
        &self,
        tenant: &str,
        from_ms: u64,
        to_ms: u64,
        model_key: Option<&str>,
        after: Option<&str>,
        limit: usize,
    ) -> Result<(Vec<UsageRecord>, Option<String>), UsageRefusal>;

    /// Day buckets of `tenant` between `from_day` and `to_day` inclusive,
    /// priced against `catalog`. Reads buckets only, never records. A tenant
    /// with no rows gets an empty result.
    fn usage_rollup(
        &self,
        tenant: &str,
        catalog: &PriceCatalog,
        from_day: u64,
        to_day: u64,
    ) -> Result<Rollup, UsageRefusal>;

    /// The window `[from_ms, to_ms]` of `tenant`'s records folded by
    /// `group_by` (MEDULLA-DECISION-ENGINE-R801.9), in key order. Reads the
    /// tenant's own record rows only. A cost is the sum of the prices in force at
    /// each record's time, in the currency those prices were recorded in; it is
    /// `None` when any call has no price or two currencies meet, and no
    /// conversion is ever made. `latency_p95_ms` is the nearest-rank 95th
    /// percentile of the calls' `latency_ms`.
    fn usage_groups(
        &self,
        tenant: &str,
        catalog: &PriceCatalog,
        from_ms: u64,
        to_ms: u64,
        group_by: UsageGroupBy,
    ) -> Result<Vec<UsageGroupRollup>, UsageRefusal>;

    /// The newest `recorded_at_ms` of `tenant`'s ledger: the last ingested event
    /// time (MEDULLA-DECISION-ENGINE-R801.9). Held as one row that every append
    /// advances in its own transaction; a ledger written before the row existed
    /// is read once from its record keys. `None` when the tenant has no records.
    fn usage_watermark(&self, tenant: &str) -> Result<Option<u64>, UsageRefusal>;

    /// The newest `n` distinct runs of `(child_id, operation)`, newest first.
    /// A run is `errored` when any of its records has outcome `error`.
    fn recent_runs(
        &self,
        tenant: &str,
        child_id: &str,
        operation: &str,
        n: usize,
    ) -> Result<Vec<RunOutcome>, UsageRefusal>;

    /// The cost in micro-units of every ledger record of `run_id` in `tenant`,
    /// priced against `catalog`; `None` when the run has no record or any of
    /// its records has no price (MEDULLA-DECISION-ENGINE-R803.7).
    fn run_cost_micro(
        &self,
        tenant: &str,
        run_id: &str,
        catalog: &PriceCatalog,
    ) -> Result<Option<u64>, UsageRefusal>;

    /// The newest `n` distinct runs of `(child_id, operation)` whose newest
    /// record is at or after `since_ms`, newest first, each folded into one
    /// observation (MEDULLA-DECISION-ENGINE-R158.7). `cost_micro` is priced
    /// against `catalog` and is `None` when any record of the run has no price.
    fn recent_run_windows(
        &self,
        tenant: &str,
        child_id: &str,
        operation: &str,
        n: usize,
        since_ms: u64,
        catalog: &PriceCatalog,
    ) -> Result<Vec<RunWindow>, UsageRefusal>;
}

impl UsageLedgerExt for AgentLibraryStore {
    fn append_usage(
        &self,
        tenant: &str,
        principal: &str,
        catalog: &PriceCatalog,
        records: &[UsageRecord],
        appended_at_ms: u64,
    ) -> Result<AppendReceipt, UsageRefusal> {
        validate_batch(tenant, records)?;
        let normalized: Vec<UsageRecord> = records
            .iter()
            .map(|record| UsageRecord {
                model_key: normalize_model_key(catalog, &record.model_key),
                ..record.clone()
            })
            .collect();
        let batch_digest = digest_text(BATCH_DIGEST_DOMAIN, &normalized);
        let line = UsageAuditLine {
            tenant: tenant.to_string(),
            principal: principal.to_string(),
            batch_digest: batch_digest.clone(),
            record_count: normalized.len() as u64,
            appended_at_ms,
        };
        // Serialize before the transaction so an encoding failure writes nothing.
        let mut rows: Vec<(u64, String, u64, Vec<u8>)> = Vec::with_capacity(normalized.len());
        for record in &normalized {
            rows.push((
                record.recorded_at_ms,
                record.model_key.clone(),
                record.recorded_at_ms / DAY_MS,
                encode(record)?,
            ));
        }
        let line_bytes = encode(&line)?;
        let mut failure: Option<UsageRefusal> = None;
        let result = self.maintain_control_rows(tenant, "usage_ledger_append", |owner| {
            let mut table = owner.open_table(DECISION_ARTIFACTS)?;
            let mut seq_in_batch: BTreeMap<u64, usize> = BTreeMap::new();
            // The watermark row only advances once it exists; a ledger that holds
            // records but no row stays on the keyed read until it is rebuilt.
            let mark_key = watermark_key(tenant);
            let held = match table.get((tenant, mark_key.as_str())).map_err(store)? {
                Some(row) => decode::<u64>(row.value()).ok(),
                None => None,
            };
            let mut legacy = false;
            if held.is_none() {
                let records = record_prefix(tenant);
                if let Some(row) = table
                    .range((tenant, records.as_str())..)
                    .map_err(store)?
                    .next()
                {
                    let (key, _) = row.map_err(store)?;
                    legacy = key.value().0 == tenant && key.value().1.starts_with(&records);
                }
            }
            for (index, (recorded_at_ms, model_key, day, bytes)) in rows.iter().enumerate() {
                let prefix = format!("usage:{tenant}/{recorded_at_ms:020}/");
                let mut existing = 0usize;
                for row in table.range((tenant, prefix.as_str())..).map_err(store)? {
                    let (key, _) = row.map_err(store)?;
                    if key.value().0 != tenant || !key.value().1.starts_with(&prefix) {
                        break;
                    }
                    existing += 1;
                }
                let seq = seq_in_batch.entry(*recorded_at_ms).or_insert(existing);
                let key = record_key(tenant, *recorded_at_ms, *seq);
                *seq += 1;
                table
                    .insert((tenant, key.as_str()), bytes.as_slice())
                    .map_err(store)?;

                let bucket = bucket_key(tenant, model_key, *day);
                let mut sums = match table.get((tenant, bucket.as_str())).map_err(store)? {
                    Some(row) => match decode::<DayBucket>(row.value()) {
                        Ok(sums) => sums,
                        Err(refusal) => {
                            failure = Some(refusal);
                            return Err("usage bucket row is unreadable".to_string());
                        }
                    },
                    None => DayBucket::default(),
                };
                let record = &normalized[index];
                sums.calls += 1;
                sums.tokens_in += record.tokens_in;
                sums.tokens_out += record.tokens_out;
                sums.tokens_cached += record.tokens_cached;
                if record.outcome == UsageOutcome::Error {
                    sums.errors += 1;
                }
                let encoded = match encode(&sums) {
                    Ok(bytes) => bytes,
                    Err(refusal) => {
                        failure = Some(refusal);
                        return Err("usage bucket row cannot be encoded".to_string());
                    }
                };
                table
                    .insert((tenant, bucket.as_str()), encoded.as_slice())
                    .map_err(store)?;
            }
            let newest = rows.iter().map(|row| row.0).max();
            if let Some(newest) = newest.filter(|_| !legacy) {
                let key = mark_key.as_str();
                if held.is_none_or(|held| newest > held) {
                    let bytes = match encode(&newest) {
                        Ok(bytes) => bytes,
                        Err(refusal) => {
                            failure = Some(refusal);
                            return Err("usage watermark cannot be encoded".to_string());
                        }
                    };
                    table
                        .insert((tenant, key), bytes.as_slice())
                        .map_err(store)?;
                }
            }
            let prefix = format!("usage-audit:{tenant}/{appended_at_ms:020}/");
            let mut existing = 0usize;
            for row in table.range((tenant, prefix.as_str())..).map_err(store)? {
                let (key, _) = row.map_err(store)?;
                if key.value().0 != tenant || !key.value().1.starts_with(&prefix) {
                    break;
                }
                existing += 1;
            }
            let key = audit_key(tenant, appended_at_ms, existing);
            table
                .insert((tenant, key.as_str()), line_bytes.as_slice())
                .map_err(store)?;
            Ok(())
        });
        match result {
            Ok(()) => Ok(AppendReceipt {
                appended: normalized.len(),
                batch_digest,
            }),
            Err(detail) => Err(failure.unwrap_or(UsageRefusal::Store(detail))),
        }
    }

    fn put_price(&self, tenant: &str, entry: &PriceEntry) -> Result<(), UsageRefusal> {
        self.put_prices(tenant, std::slice::from_ref(entry))
    }

    fn put_prices(&self, tenant: &str, entries: &[PriceEntry]) -> Result<(), UsageRefusal> {
        let mut encoded = Vec::with_capacity(entries.len());
        for entry in entries {
            encoded.push((
                price_prefix(tenant, &entry.model_key),
                price_key(tenant, &entry.model_key, entry.valid_from_ms),
                entry.valid_from_ms,
                encode(entry)?,
            ));
        }
        let mut failure: Option<UsageRefusal> = None;
        let result = self.maintain_control_rows(tenant, "usage_ledger_price", |owner| {
            let mut table = owner.open_table(DECISION_ARTIFACTS)?;
            for (prefix, key, valid_from_ms, bytes) in &encoded {
                if let Some(row) = table.get((tenant, key.as_str())).map_err(store)? {
                    if row.value() == bytes.as_slice() {
                        continue;
                    }
                }
                let mut latest: Option<u64> = None;
                for row in table.range((tenant, prefix.as_str())..).map_err(store)? {
                    let (row_key, _) = row.map_err(store)?;
                    if row_key.value().0 != tenant
                        || !row_key.value().1.starts_with(prefix.as_str())
                    {
                        break;
                    }
                    latest = row_key.value().1[prefix.len()..].parse::<u64>().ok();
                }
                if latest.is_some_and(|latest| *valid_from_ms <= latest) {
                    failure = Some(UsageRefusal::PriceWindowOverlap);
                    return Err("price window overlaps the latest entry".to_string());
                }
                table
                    .insert((tenant, key.as_str()), bytes.as_slice())
                    .map_err(store)?;
            }
            Ok(())
        });
        match result {
            Ok(()) => Ok(()),
            Err(detail) => Err(failure.unwrap_or(UsageRefusal::Store(detail))),
        }
    }

    fn price_entries(&self, tenant: &str) -> Result<Vec<PriceEntry>, UsageRefusal> {
        let mut out = Vec::new();
        let mut after: Option<String> = None;
        loop {
            let page = self.decision_artifacts_page(
                tenant,
                &format!("price:{tenant}/"),
                after.as_deref(),
                SCAN_PAGE,
            )?;
            let Some((last, _)) = page.last() else { break };
            after = Some(last.clone());
            let full = page.len() == SCAN_PAGE;
            for (_, bytes) in &page {
                out.push(decode::<PriceEntry>(bytes)?);
            }
            if !full {
                break;
            }
        }
        Ok(out)
    }

    fn usage_records(
        &self,
        tenant: &str,
        from_ms: u64,
        to_ms: u64,
        model_key: Option<&str>,
        after: Option<&str>,
        limit: usize,
    ) -> Result<(Vec<UsageRecord>, Option<String>), UsageRefusal> {
        let prefix = record_prefix(tenant);
        let start = match after {
            Some(cursor) => {
                let bytes = hex::decode(cursor).map_err(|_| UsageRefusal::BadCursor)?;
                let key = String::from_utf8(bytes).map_err(|_| UsageRefusal::BadCursor)?;
                if !key.starts_with(&prefix) {
                    return Err(UsageRefusal::BadCursor);
                }
                key
            }
            None => format!("{prefix}{from_ms:020}/"),
        };
        let wanted = match model_key {
            Some(raw) => {
                let catalog = PriceCatalog {
                    aliases: BTreeMap::new(),
                    entries: self.price_entries(tenant)?,
                };
                Some(normalize_model_key(&catalog, raw))
            }
            None => None,
        };
        let mut out: Vec<UsageRecord> = Vec::new();
        let mut last_key: Option<String> = None;
        let mut cursor = start;
        'scan: loop {
            let page =
                self.decision_artifacts_page(tenant, &prefix, Some(&cursor), USAGE_READ_PAGE)?;
            let Some((last, _)) = page.last() else { break };
            cursor = last.clone();
            let full = page.len() == USAGE_READ_PAGE;
            for (key, bytes) in &page {
                let record = decode::<UsageRecord>(bytes)?;
                if record.recorded_at_ms > to_ms {
                    break 'scan;
                }
                if record.recorded_at_ms < from_ms {
                    continue;
                }
                if wanted.as_deref().is_some_and(|w| record.model_key != w) {
                    continue;
                }
                out.push(record);
                last_key = Some(key.clone());
                if out.len() == limit {
                    break 'scan;
                }
            }
            if !full {
                break;
            }
        }
        let next_cursor = if out.len() == limit {
            last_key.map(hex::encode)
        } else {
            None
        };
        Ok((out, next_cursor))
    }

    fn usage_rollup(
        &self,
        tenant: &str,
        catalog: &PriceCatalog,
        from_day: u64,
        to_day: u64,
    ) -> Result<Rollup, UsageRefusal> {
        let mut days = Vec::new();
        let mut rows_read = 0usize;
        let prefix = bucket_prefix(tenant);
        let mut after: Option<String> = None;
        loop {
            let page =
                self.decision_artifacts_page(tenant, &prefix, after.as_deref(), SCAN_PAGE)?;
            let Some((last, _)) = page.last() else { break };
            after = Some(last.clone());
            let full = page.len() == SCAN_PAGE;
            for (key, bytes) in &page {
                rows_read += 1;
                let Some((model_key, day)) = key[prefix.len()..].rsplit_once('/') else {
                    continue;
                };
                let Ok(day) = day.parse::<u64>() else {
                    continue;
                };
                if day < from_day || day > to_day {
                    continue;
                }
                let sums = decode::<DayBucket>(bytes)?;
                let cost_micro =
                    price_at(catalog, model_key, day * DAY_MS + DAY_MS - 1).and_then(|price| {
                        cost_of(price, sums.tokens_in, sums.tokens_cached, sums.tokens_out)
                    });
                days.push(DayRollup {
                    model_key: model_key.to_string(),
                    day,
                    calls: sums.calls,
                    tokens_in: sums.tokens_in,
                    tokens_out: sums.tokens_out,
                    tokens_cached: sums.tokens_cached,
                    errors: sums.errors,
                    cost_micro,
                    currency: price_at(catalog, model_key, day * DAY_MS + DAY_MS - 1)
                        .filter(|_| cost_micro.is_some())
                        .map(|price| price.currency.clone())
                        .filter(|currency| !currency.is_empty()),
                });
            }
            if !full {
                break;
            }
        }
        Ok(Rollup { days, rows_read })
    }

    fn usage_groups(
        &self,
        tenant: &str,
        catalog: &PriceCatalog,
        from_ms: u64,
        to_ms: u64,
        group_by: UsageGroupBy,
    ) -> Result<Vec<UsageGroupRollup>, UsageRefusal> {
        let prefix = record_prefix(tenant);
        let mut groups: BTreeMap<String, GroupAcc> = BTreeMap::new();
        let mut cursor = format!("{prefix}{from_ms:020}/");
        'scan: loop {
            let page =
                self.decision_artifacts_page(tenant, &prefix, Some(&cursor), USAGE_READ_PAGE)?;
            let Some((last, _)) = page.last() else { break };
            cursor = last.clone();
            let full = page.len() == USAGE_READ_PAGE;
            for (_, bytes) in &page {
                let record = decode::<UsageRecord>(bytes)?;
                if record.recorded_at_ms > to_ms {
                    break 'scan;
                }
                if record.recorded_at_ms < from_ms {
                    continue;
                }
                let key = match group_by {
                    UsageGroupBy::Model => record.model_key.clone(),
                    UsageGroupBy::Project => record.project_id.clone(),
                    UsageGroupBy::Agent => record.agent_id.clone(),
                };
                let priced = priced(&record, catalog);
                groups.entry(key).or_default().add(&record, priced);
            }
            if !full {
                break;
            }
        }
        Ok(groups
            .into_iter()
            .map(|(key, acc)| acc.finish(key))
            .collect())
    }

    fn usage_watermark(&self, tenant: &str) -> Result<Option<u64>, UsageRefusal> {
        let held = self.decision_artifacts_page(tenant, &watermark_prefix(tenant), None, 1)?;
        if let Some((_, bytes)) = held.first() {
            return decode::<u64>(bytes).map(Some);
        }
        let prefix = record_prefix(tenant);
        let mut newest: Option<u64> = None;
        let mut after: Option<String> = None;
        loop {
            let page =
                self.decision_artifacts_page(tenant, &prefix, after.as_deref(), SCAN_PAGE)?;
            let Some((last, _)) = page.last() else { break };
            after = Some(last.clone());
            let full = page.len() == SCAN_PAGE;
            for (key, _) in &page {
                let stamp = key[prefix.len()..]
                    .split('/')
                    .next()
                    .and_then(|ms| ms.parse::<u64>().ok());
                newest = newest.max(stamp);
            }
            if !full {
                break;
            }
        }
        Ok(newest)
    }

    fn recent_runs(
        &self,
        tenant: &str,
        child_id: &str,
        operation: &str,
        n: usize,
    ) -> Result<Vec<RunOutcome>, UsageRefusal> {
        let catalog = PriceCatalog {
            aliases: BTreeMap::new(),
            entries: Vec::new(),
        };
        Ok(self
            .recent_run_windows(tenant, child_id, operation, n, 0, &catalog)?
            .into_iter()
            .map(|run| RunOutcome {
                run_id: run.run_id,
                errored: run.errored,
            })
            .collect())
    }

    fn run_cost_micro(
        &self,
        tenant: &str,
        run_id: &str,
        catalog: &PriceCatalog,
    ) -> Result<Option<u64>, UsageRefusal> {
        let prefix = record_prefix(tenant);
        let mut after: Option<String> = None;
        let mut total: Option<u64> = None;
        loop {
            let page =
                self.decision_artifacts_page(tenant, &prefix, after.as_deref(), SCAN_PAGE)?;
            let Some((last, _)) = page.last() else { break };
            after = Some(last.clone());
            let full = page.len() == SCAN_PAGE;
            for (_, bytes) in &page {
                let record = decode::<UsageRecord>(bytes)?;
                if record.run_id != run_id {
                    continue;
                }
                let Some(cost) = cost_micro(&record, catalog) else {
                    return Ok(None);
                };
                total = Some(total.unwrap_or(0).saturating_add(cost));
            }
            if !full {
                break;
            }
        }
        Ok(total)
    }

    fn recent_run_windows(
        &self,
        tenant: &str,
        child_id: &str,
        operation: &str,
        n: usize,
        since_ms: u64,
        catalog: &PriceCatalog,
    ) -> Result<Vec<RunWindow>, UsageRefusal> {
        let mut runs: BTreeMap<String, RunWindow> = BTreeMap::new();
        let prefix = record_prefix(tenant);
        let mut after: Option<String> = None;
        loop {
            let page =
                self.decision_artifacts_page(tenant, &prefix, after.as_deref(), SCAN_PAGE)?;
            let Some((last, _)) = page.last() else { break };
            after = Some(last.clone());
            let full = page.len() == SCAN_PAGE;
            for (_, bytes) in &page {
                let record = decode::<UsageRecord>(bytes)?;
                if record.child_id != child_id || record.operation != operation {
                    continue;
                }
                let cost = cost_micro(&record, catalog);
                let entry = runs.entry(record.run_id.clone()).or_insert(RunWindow {
                    run_id: record.run_id.clone(),
                    errored: false,
                    newest_at_ms: 0,
                    latency_ms: 0,
                    cost_micro: Some(0),
                });
                entry.newest_at_ms = entry.newest_at_ms.max(record.recorded_at_ms);
                entry.errored |= record.outcome == UsageOutcome::Error;
                entry.latency_ms = entry.latency_ms.saturating_add(record.latency_ms);
                entry.cost_micro = match (entry.cost_micro, cost) {
                    (Some(sum), Some(add)) => Some(sum.saturating_add(add)),
                    _ => None,
                };
            }
            if !full {
                break;
            }
        }
        let mut ordered: Vec<RunWindow> = runs
            .into_values()
            .filter(|run| run.newest_at_ms >= since_ms)
            .collect();
        ordered.sort_by(|a, b| {
            b.newest_at_ms
                .cmp(&a.newest_at_ms)
                .then_with(|| a.run_id.cmp(&b.run_id))
        });
        ordered.truncate(n);
        Ok(ordered)
    }
}

#[cfg(test)]
mod tests;
