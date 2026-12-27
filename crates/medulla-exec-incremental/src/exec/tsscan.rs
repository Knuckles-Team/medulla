//! The native time-series SOURCE (`TSSCAN`, CONCEPT:MEDULLA-KG.query.native-time-series) and the
//! in-txn staged-series overlay it reads (CONCEPT:MEDULLA-KG.query.txn-tsdb-read-your).
//!
//! **Fidelity (EH-521).** One row per point per series: the row id is `series@ts`
//! ([`crate::rowset::series_row_id`]), so two series' points at one timestamp are two rows
//! (a bare-ts id silently dropped every series but the first). Every field of the point
//! is carried EXACTLY as an `f64` value channel `v0..vk` (the side table of
//! [`RowSet::with_values`]); the `f32` score is `v0` narrowed, for the rank currency only.

use std::collections::BTreeMap;

use crate::rowset::{series_row_id, RowSet, ValueChannels};

/// An in-memory overlay of a transaction's STAGED, uncommitted time-series points
/// (CONCEPT:MEDULLA-KG.query.txn-tsdb-read-your) — the in-txn tsdb read-your-own-writes source. The native
/// [`medulla_tsdb::store::SeriesStore`] is redb-file-backed with no in-memory overlay, so an
/// in-txn `Op::TsScan` cannot see the txn's own staged `measurements` through it; this
/// dep-free map (series id → its staged `(ts_ns, field_values)` points) is consulted
/// alongside the committed store and MERGED so the txn reads its own writes while an
/// off-txn read (no overlay attached) sees committed only. Points are stored verbatim
/// as staged (`i64` nanoseconds, matching `GraphTxnState.measurements`); the scan trims
/// them to the requested window and carries every field value, exactly as the
/// committed-store path does.
#[derive(Debug, Default, Clone)]
pub struct StagedSeries {
    series: std::collections::HashMap<String, Vec<(i64, Vec<f64>)>>,
}

impl StagedSeries {
    /// An empty overlay.
    pub fn new() -> Self {
        Self::default()
    }

    /// Stage a batch of `(ts_ns, field_values)` points for `series` (appended — a series
    /// may be staged across several `INSERT INTO series …` in one txn).
    pub fn push_points(&mut self, series: &str, points: impl IntoIterator<Item = (i64, Vec<f64>)>) {
        self.series
            .entry(series.to_string())
            .or_default()
            .extend(points);
    }

    /// True when nothing is staged (the executor then behaves as if no overlay were
    /// attached).
    pub fn is_empty(&self) -> bool {
        self.series.is_empty()
    }

    /// The staged points of `series` within `[from_ns, to_ns)`, every field kept.
    fn range(&self, series: &str, from_ns: i64, to_ns: i64) -> Vec<(i64, Vec<f64>)> {
        self.series
            .get(series)
            .map(|pts| {
                pts.iter()
                    .filter(|(ts, vals)| *ts >= from_ns && *ts < to_ns && !vals.is_empty())
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// Where a scan reads committed points: the store and its verified `(tenant, graph)` scope.
pub struct CommittedSeries<'a> {
    pub store: Option<&'a medulla_tsdb::store::SeriesStore>,
    pub tenant: Option<&'a str>,
    pub graph: Option<&'a str>,
}

impl CommittedSeries<'_> {
    /// The committed points. A plan without the store or its scope is refused, because no points
    /// would say that the series has none (MEDULLA-FEDERATED-QUERY-R769.1).
    fn range(
        &self,
        series: &str,
        from_ns: i64,
        to_ns: i64,
    ) -> Result<Vec<(i64, Vec<f64>)>, String> {
        let (Some(store), Some(tenant), Some(graph)) = (self.store, self.tenant, self.graph) else {
            return Err(super::index_not_ready("time series store", "absent"));
        };
        let points = store
            .range_scoped(
                &medulla_tsdb::store::SeriesKey::new(tenant, graph, series),
                from_ns,
                to_ns,
            )
            .map_err(|error| error.to_string())?;
        Ok(points
            .into_iter()
            .filter(|p| !p.values.is_empty())
            .map(|p| (p.ts, p.values))
            .collect())
    }
}

impl CommittedSeries<'_> {
    /// The latest committed point of `series` at or before `at_ns`, `None` when the store,
    /// its scope or the series holds none (MEDULLA-FEDERATED-QUERY-R078.7). Several versions
    /// of one timestamp read as the last one, the latest correction.
    pub fn latest_at_or_before(
        &self,
        series: &str,
        at_ns: i64,
    ) -> Result<Option<(i64, Vec<f64>)>, String> {
        Ok(self
            .range(series, 0, at_ns.saturating_add(1))?
            .into_iter()
            .max_by_key(|(ts, _)| *ts))
    }
}

/// SOURCE (time-series): read the points of each id in `series` within the `[from, to)`
/// window and emit one row per point per series — `id` = `series@ts`, `score` = field 0
/// narrowed to `f32`, value channels `v0..vk` = every field exactly — so a downstream
/// `Rank`/`Limit`/`Filter`/`DERIVE` fuses the time-series leg with the other legs in ONE
/// plan (tsdb-in-plan fusion, CONCEPT:MEDULLA-KG.query.native-time-series).
///
/// Bounds are `f64` SECONDS on the wire; the store's range is half-open `[from, to)` in
/// nanoseconds. An unknown series or an empty point contributes nothing; without the store the
/// stage is refused, unless the transaction staged every series it asks for;
/// a stored series that can not be read refuses with its name. Rows are ordered by series (in request order), then by timestamp.
///
/// Several committed versions of one point (a correction, a derived series' revision,
/// EH-524) read as the LATEST one. CONCEPT:MEDULLA-KG.query.txn-tsdb-read-your — when a
/// [`StagedSeries`] overlay is attached, the transaction's OWN staged point shadows the
/// committed one at that timestamp (RYOW precedence), and staged-only points are visible
/// before commit. With no overlay the committed store is read alone.
pub fn tsdb_scan_op(
    committed: &CommittedSeries<'_>,
    staged: Option<&StagedSeries>,
    series: &[String],
    from: f64,
    to: f64,
) -> Result<RowSet, String> {
    const NS_PER_S: f64 = 1e9;
    let from_ns = (from.max(0.0) * NS_PER_S) as i64;
    let to_ns = (to.max(0.0) * NS_PER_S) as i64;
    let mut scored: Vec<(String, f32)> = Vec::new();
    let mut values = ValueChannels::new();
    for sid in series {
        // The store keeps every version of a point (equal timestamps in arrival order):
        // the last one is the latest correction. Staged points then shadow committed.
        // Without a store a series can only be one that the transaction staged itself.
        let own = committed.store.is_none() && staged.is_some_and(|s| s.series.contains_key(sid));
        let stored = if own {
            Vec::new()
        } else {
            committed.range(sid, from_ns, to_ns)?
        };
        let mut merged: BTreeMap<i64, Vec<f64>> = stored.into_iter().collect();
        merged.extend(
            staged
                .map(|s| s.range(sid, from_ns, to_ns))
                .unwrap_or_default(),
        );
        for (ts, vals) in merged {
            let id = series_row_id(sid, ts);
            scored.push((id.clone(), vals[0] as f32));
            values.entry(id).or_insert_with(|| value_channels(&vals));
        }
    }
    Ok(RowSet::from_scored(scored).with_values(values))
}

/// A point's fields as the `v0..vk` channels.
fn value_channels(vals: &[f64]) -> BTreeMap<String, f64> {
    vals.iter()
        .enumerate()
        .map(|(i, &v)| (format!("v{i}"), v))
        .collect()
}
