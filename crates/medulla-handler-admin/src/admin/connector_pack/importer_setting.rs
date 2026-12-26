//! The operator's bootstrap importers in the hash form (MEDULLA-TYPED-PACKS-R074.2).
//!
//! `MEDULLA_CONNECTOR_PACK_IMPORTERS` names agent ids. An entry that names a principal
//! persistence id names nobody who can import, so the engine says so at the start, in the
//! readiness report and in the refusal. It never converts the entry.

use medulla_method_contract::readiness_report::Warmup;
use medulla_persistence_catalog_ledgers::connector_pack::admin::PERSISTENCE_ID_PREFIX;

/// The setting the bootstrap importers come from.
const SETTING: &str = "MEDULLA_CONNECTOR_PACK_IMPORTERS";

/// The name the readiness report lists the setting under.
const READINESS_NAME: &str = "connector_pack_importers";

/// Whether `importer` is a principal persistence id, which is no agent id.
pub(super) fn is_hash(importer: &str) -> bool {
    importer.starts_with(PERSISTENCE_ID_PREFIX)
}

/// The entries of `configured` in the hash form: the position, counted from one, and the
/// connector.
fn hash_entries(configured: &str) -> Vec<(usize, &str)> {
    configured
        .split(',')
        .enumerate()
        .filter_map(|(index, entry)| {
            let (connector, importer) = entry.trim().split_once('=')?;
            is_hash(importer.trim()).then(|| (index + 1, connector.trim()))
        })
        .collect()
}

/// How `configured` reads in the readiness report: `None` when every entry names an agent id.
/// The text holds positions and no value.
fn refused_imports(configured: &str, since_unix_ms: u64) -> Option<Warmup> {
    let positions: Vec<String> = hash_entries(configured)
        .into_iter()
        .map(|(position, _)| position.to_string())
        .collect();
    (!positions.is_empty()).then(|| Warmup {
        name: READINESS_NAME.to_string(),
        state_text: "failed".to_string(),
        since_unix_ms,
        took_ms: None,
        waiting: 0,
        waited_calls: 0,
        waited_ms: 0,
        gave_up: 0,
        reason: Some(format!(
            "imports refused: old importer form in {SETTING}, entry {}; write \
             '<connector>=<agent id>'",
            positions.join(", ")
        )),
    })
}

/// Name every hash entry of `configured` in the log and in the readiness report.
pub fn report(configured: Option<&str>) {
    let configured = configured.unwrap_or_default();
    for (position, connector) in hash_entries(configured) {
        tracing::error!(
            code = "INVALID_IMPORTER",
            setting = SETTING,
            entry = position,
            connector,
            "imports refused: the entry names a principal hash; write '<connector>=<agent id>'"
        );
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64);
    if let Some(refused) = refused_imports(configured, now) {
        medulla_observe::warmups()
            .register(READINESS_NAME, std::sync::Arc::new(move || refused.clone()));
    }
}

/// Why a connector whose importer is a hash has none, for a refused import.
pub(super) fn refusal() -> String {
    format!(
        "has no usable importer: {SETTING} names a principal hash where '<connector>=<agent id>' \
         belongs"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-TYPED-PACKS-R074.2
    #[test]
    fn a_hash_entry_is_named_by_its_position_and_never_by_its_value() {
        let configured = "files=agent:files, web=principal:sha256:00aa ,*=principal:sha256:11bb";
        assert_eq!(hash_entries(configured), [(2, "web"), (3, "*")]);
        let refused = refused_imports(configured, 7).expect("two entries are refused");
        assert_eq!(
            (refused.state_text.as_str(), refused.since_unix_ms),
            ("failed", 7)
        );
        let reason = refused.reason.expect("the report says why");
        assert!(
            reason.starts_with("imports refused: old importer form"),
            "{reason}"
        );
        assert!(
            reason.contains("MEDULLA_CONNECTOR_PACK_IMPORTERS, entry 2, 3;"),
            "{reason}"
        );
        assert!(
            !reason.contains("00aa") && !reason.contains("11bb"),
            "{reason}"
        );
    }

    // spec: MEDULLA-TYPED-PACKS-R074.2
    #[test]
    fn agent_ids_are_reported_as_nothing() {
        for configured in ["", "*=agent:one", "files=agent:files,*=service:arbora"] {
            assert_eq!(refused_imports(configured, 0), None, "{configured}");
        }
    }
}
