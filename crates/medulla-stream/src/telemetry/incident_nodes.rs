//! The stored shape of a served incident (MEDULLA-UNIFIED-DATA-PLANE-R760.3): how an
//! [`IncidentRecord`] and its `HealthAnomaly` evidence become graph nodes and edges, and
//! how they read back. The readings of one series that one call adds are one evidence row. The served incident methods and the quality
//! evaluation job (MEDULLA-UNIFIED-DATA-PLANE-R762.3) both write incidents through these
//! functions, so there is one stored shape.

use std::collections::BTreeMap;

use medulla_catalog_types::incident::{AnomalyReading, IncidentRecord, IncidentStatus};
use medulla_types_contract::contract::Digest256;
use serde_json::{json, Map, Value};

/// The node type of a served incident.
pub const INCIDENT_TYPE: &str = "Incident";
/// The node type of the evidence one call added to an incident for one series.
pub const HEALTH_ANOMALY_TYPE: &str = "HealthAnomaly";
/// The property holding the canonical JSON of the [`IncidentRecord`] without its readings; an
/// `Incident` node without it (a CEP-derived fact) is not a served incident.
pub const INCIDENT_RECORD_PROPERTY: &str = "incident_record";
/// Incident → evidence edge relation.
pub const HAS_EVIDENCE: &str = "hasEvidence";
/// The property of an evidence row that holds its readings as `[at_ms, observed, baseline]`, in
/// the order of their time. This is the one place where a reading is stored.
pub const READINGS_PROPERTY: &str = "readings";
/// Most readings of one evidence row. A series with more of them in one call has further rows.
pub const MAX_READINGS_OF_A_ROW: usize = 4_096;
/// Most node and edge operations one incident write carries.
pub const MAX_INCIDENT_OPERATIONS: usize = 50_000;

/// The unresolved incidents of `tenant` among the stored `Incident` nodes, each with the readings
/// of its evidence rows. `linked` gives the nodes that an incident has edges to. A node that is no
/// served incident is left out; an evidence row that does not read is an error, because an
/// incident with missing readings would take them in again.
pub fn unresolved_incidents(
    nodes: impl IntoIterator<Item = Vec<u8>>,
    tenant: &str,
    linked: impl Fn(&str) -> Result<Vec<Vec<u8>>, String>,
) -> Result<Vec<IncidentRecord>, String> {
    let mut found = Vec::new();
    for properties in nodes {
        let Some(mut record) = incident_header(&properties) else {
            continue;
        };
        if record.tenant != tenant || record.status == IncidentStatus::Resolved {
            continue;
        }
        for row in linked(&record.id)? {
            record.evidence.extend(readings_of(&row)?);
        }
        record.evidence.sort_by(in_time_order);
        found.push(record);
    }
    Ok(found)
}

/// The record a stored `Incident` node carries, without readings, or `None` for a node that is
/// not a served incident.
fn incident_header(properties: &[u8]) -> Option<IncidentRecord> {
    let node = medulla_types::msgpack::decode_property_value(properties).ok()?;
    let body = node.get(INCIDENT_RECORD_PROPERTY)?.as_str()?;
    serde_json::from_str(body).ok()
}

/// The readings of an evidence row; none for any other node.
fn readings_of(properties: &[u8]) -> Result<Vec<AnomalyReading>, String> {
    let unreadable = || "an evidence row of an incident does not read".to_string();
    let node =
        medulla_types::msgpack::decode_property_value(properties).map_err(|_| unreadable())?;
    let Some(kept) = node.get(READINGS_PROPERTY) else {
        return Ok(Vec::new());
    };
    if node.get("type").and_then(Value::as_str) != Some(HEALTH_ANOMALY_TYPE) {
        return Ok(Vec::new());
    }
    let text = |name: &str| node.get(name).and_then(Value::as_str).map(str::to_string);
    let (entity_ref, signal) = text("entity_ref")
        .zip(text("signal"))
        .ok_or_else(unreadable)?;
    let kept: Vec<(u64, f64, f64)> =
        serde_json::from_value(kept.clone()).map_err(|_| unreadable())?;
    Ok(kept
        .into_iter()
        .map(|(at_ms, observed, baseline)| AnomalyReading {
            entity_ref: entity_ref.clone(),
            signal: signal.clone(),
            observed,
            baseline,
            at_ms,
        })
        .collect())
}

fn in_time_order(a: &AnomalyReading, b: &AnomalyReading) -> std::cmp::Ordering {
    (a.at_ms, &a.entity_ref, &a.signal).cmp(&(b.at_ms, &b.entity_ref, &b.signal))
}

/// The readings one call added to an incident, by series and in the order of their time.
fn evidence_rows(added: &[AnomalyReading]) -> Vec<Vec<&AnomalyReading>> {
    let mut series: BTreeMap<(&str, &str), Vec<&AnomalyReading>> = BTreeMap::new();
    for reading in added {
        series
            .entry((&reading.entity_ref, &reading.signal))
            .or_default()
            .push(reading);
    }
    let mut rows = Vec::new();
    for mut readings in series.into_values() {
        readings.sort_by(|a, b| in_time_order(a, b));
        rows.extend(readings.chunks(MAX_READINGS_OF_A_ROW).map(<[_]>::to_vec));
    }
    rows
}

/// The id of an evidence row, from the incident, the series and the times of its readings.
fn evidence_id(incident_id: &str, readings: &[&AnomalyReading]) -> String {
    let mut key = String::from(incident_id);
    if let Some(first) = readings.first() {
        key.push_str(&format!("|{}|{}", first.entity_ref, first.signal));
    }
    for reading in readings {
        key.push_str(&format!("|{}", reading.at_ms));
    }
    let digest = Digest256::sha256(key.as_bytes()).to_hex();
    format!("anom-{}", &digest[..32])
}

/// The properties of an evidence row. `observed`, `baseline` and `at_ms` are those of the reading
/// that began it, so a question about an anomaly reads them as of a single reading.
fn evidence_properties(readings: &[&AnomalyReading]) -> Option<Map<String, Value>> {
    let (first, last) = (readings.first()?, readings.last()?);
    let observed = || readings.iter().map(|reading| reading.observed);
    let kept: Vec<_> = readings
        .iter()
        .map(|reading| (reading.at_ms, reading.observed, reading.baseline))
        .collect();
    let value = json!({
        "type": HEALTH_ANOMALY_TYPE,
        "entity_ref": first.entity_ref,
        "signal": first.signal,
        "observed": first.observed,
        "baseline": first.baseline,
        "at_ms": first.at_ms,
        "last_at_ms": last.at_ms,
        "reading_count": readings.len(),
        "lowest": observed().fold(f64::INFINITY, f64::min),
        "highest": observed().fold(f64::NEG_INFINITY, f64::max),
        READINGS_PROPERTY: kept,
    });
    match value {
        Value::Object(properties) => Some(properties),
        _ => None,
    }
}

fn stamp(properties: &mut Map<String, Value>, tenant: &str, agent: &str) {
    properties.insert("tenant_id".into(), tenant.into());
    properties.insert("_owner".into(), agent.into());
}

/// One `upsert_node` operation per changed incident and per series of its added readings, then
/// the edges, all stamped with `tenant` and `agent`. Returns the operations and how many of them
/// are nodes. Refuses `INVALID_ARGUMENT` past
/// [`MAX_INCIDENT_OPERATIONS`].
pub fn incident_operations<'a>(
    records: impl Iterator<Item = (&'a IncidentRecord, &'a [AnomalyReading])>,
    tenant: &str,
    agent: &str,
) -> Result<(Vec<Value>, u64), String> {
    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    for (record, added) in records {
        let header = IncidentRecord {
            evidence: Vec::new(),
            ..record.clone()
        };
        let body = serde_json::to_string(&header)
            .map_err(|_| "incident record encoding failed".to_string())?;
        let mut properties = Map::new();
        properties.insert("type".into(), INCIDENT_TYPE.into());
        properties.insert(INCIDENT_RECORD_PROPERTY.into(), body.into());
        properties.insert("status".into(), json!(record.status));
        properties.insert("severity".into(), json!(record.severity));
        properties.insert(
            "signature_digest".into(),
            record.signature_digest.clone().into(),
        );
        stamp(&mut properties, tenant, agent);
        nodes.push(json!({"op": "upsert_node", "id": record.id, "properties": properties}));
        for readings in evidence_rows(added) {
            let id = evidence_id(&record.id, &readings);
            let Some(mut properties) = evidence_properties(&readings) else {
                continue;
            };
            stamp(&mut properties, tenant, agent);
            nodes.push(json!({"op": "upsert_node", "id": id, "properties": properties}));
            let mut edge = Map::from_iter([("relationship".to_string(), HAS_EVIDENCE.into())]);
            stamp(&mut edge, tenant, agent);
            edges.push(json!({
                "op": "upsert_edge",
                "source": record.id,
                "target": id,
                "properties": edge,
            }));
        }
    }
    if nodes.len() + edges.len() > MAX_INCIDENT_OPERATIONS {
        return Err("INVALID_ARGUMENT: the incident evidence exceeds one BatchUpdate".to_string());
    }
    let written = nodes.len() as u64;
    nodes.extend(edges);
    Ok((nodes, written))
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_catalog_types::incident::IncidentSeverity;

    fn record() -> IncidentRecord {
        IncidentRecord {
            id: "inc-1".into(),
            tenant: "acme".into(),
            signature_digest: "0".repeat(64),
            severity: IncidentSeverity::High,
            status: IncidentStatus::Open,
            opened_at_ms: 1,
            evidence: vec![AnomalyReading {
                entity_ref: "svc:a".into(),
                signal: "cpu".into(),
                observed: 300.0,
                baseline: 100.0,
                at_ms: 1,
            }],
            status_history: vec![IncidentStatus::Open],
        }
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R760.3
    #[test]
    fn one_batch_carries_the_incident_and_its_evidence() {
        let record = record();
        let (operations, nodes) = incident_operations(
            std::iter::once((&record, record.evidence.as_slice())),
            "acme",
            "agent-1",
        )
        .unwrap();
        assert_eq!(nodes, 2);
        assert_eq!(operations.len(), 3);
        assert_eq!(operations[0]["properties"]["tenant_id"], "acme");
        let body = operations[0]["properties"][INCIDENT_RECORD_PROPERTY]
            .as_str()
            .unwrap();
        assert!(serde_json::from_str::<IncidentRecord>(body)
            .unwrap()
            .evidence
            .is_empty());
        assert_eq!(operations[2]["op"], "upsert_edge");
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R760.6
    #[test]
    fn a_status_only_change_rewrites_no_evidence() {
        let record = record();
        let (operations, nodes) =
            incident_operations(std::iter::once((&record, &[][..])), "acme", "agent-1").unwrap();
        assert_eq!(nodes, 1);
        assert_eq!(operations.len(), 1);
        assert_eq!(operations[0]["id"], record.id.as_str());
    }

    fn packed(value: &Value) -> Vec<u8> {
        medulla_types::msgpack::encode_stored_row(value, 1 << 24).unwrap()
    }

    fn reading(signal: &str, observed: f64, at_ms: u64) -> AnomalyReading {
        AnomalyReading {
            entity_ref: "svc:a".into(),
            signal: signal.into(),
            observed,
            baseline: 100.0,
            at_ms,
        }
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R760.6
    #[test]
    fn a_series_is_one_row_that_holds_every_reading() {
        let mut record = record();
        record.evidence = (0..5_000)
            .rev()
            .map(|at| reading("cpu", 200.0 + at as f64, at))
            .chain([reading("disk", 90.0, 7)])
            .collect();
        let (operations, nodes) = incident_operations(
            std::iter::once((&record, record.evidence.as_slice())),
            "acme",
            "agent-1",
        )
        .unwrap();
        assert_eq!(
            nodes,
            1 + 2 + 1,
            "5,000 readings of one series, one of another"
        );
        let rows: Vec<&Value> = operations[1..4].iter().map(|o| &o["properties"]).collect();
        assert_eq!(rows[0]["at_ms"], 0);
        assert_eq!(rows[0]["last_at_ms"], 4_095);
        assert_eq!(rows[0]["reading_count"], 4_096);
        assert_eq!(rows[0]["lowest"], 200.0);
        assert_eq!(rows[0]["highest"], 4_295.0);
        assert_eq!(rows[2]["signal"], "disk");

        let stored = |value: &Value| packed(value);
        let read = unresolved_incidents([stored(&operations[0]["properties"])], "acme", |_| {
            Ok(rows.iter().map(|row| stored(row)).collect())
        })
        .unwrap();
        record.evidence.sort_by(in_time_order);
        assert_eq!(read, [record.clone()]);
        assert!(
            unresolved_incidents([stored(&operations[0]["properties"])], "globex", |_| Ok(
                Vec::new()
            ))
            .unwrap()
            .is_empty()
        );
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R760.6
    #[test]
    fn an_evidence_row_that_does_not_read_is_an_error() {
        let record = record();
        let header = json!({INCIDENT_RECORD_PROPERTY: serde_json::to_string(&record).unwrap()});
        let broken = json!({"type": HEALTH_ANOMALY_TYPE, READINGS_PROPERTY: "?"});
        assert!(
            unresolved_incidents([packed(&header)], "acme", |_| Ok(vec![packed(&broken)])).is_err()
        );
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R760.3
    #[test]
    fn evidence_ids_are_content_derived() {
        let (one, two) = (reading("cpu", 1.0, 1), reading("cpu", 1.0, 2));
        let a = evidence_id("inc-1", &[&one]);
        assert_eq!(a, evidence_id("inc-1", &[&one]));
        assert_ne!(a, evidence_id("inc-1", &[&one, &two]));
        assert!(a.starts_with("anom-") && a.len() == 37);
    }
}
