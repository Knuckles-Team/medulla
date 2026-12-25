//! The engine's published refusal-code registry: every closed refusal-code
//! vocabulary a served response may carry, read across all domains. It sits in
//! the protocol hub because it names every domain's codes.

/// Whether a response prefix is one of the engine's published refusal codes.
/// The enums remain the single source of truth for the generated catalog.
pub fn declared_error_code(code: &str) -> bool {
    [
        medulla_types_contract::contract::EngineErrorCode::ALL
            .iter()
            .any(|item| item.as_str() == code),
        medulla_types_contract::contract::ServerErrorCode::ALL
            .iter()
            .any(|item| item.as_str() == code),
        medulla_types_contract::contract::UqlCode::ALL
            .iter()
            .any(|item| item.as_str() == code),
        medulla_decision_statistical_types::decision::DecisionErrorCode::ALL
            .iter()
            .any(|item| item.as_str() == code),
        medulla_decision_types::decision::usage::REFUSALS
            .iter()
            .any(|item| item.as_str() == code),
        medulla_decision_statistical_types::decision::statistical::errors::StatisticalErrorCode::ALL
            .iter()
            .any(|item| item.as_str() == code),
        medulla_work_types_orchestration::orchestration::HarnessVocabularyErrorCode::ALL
            .iter()
            .any(|item| item.as_str() == code),
        medulla_work_types_orchestration::orchestration::definitions::DefinitionRefusal::ALL
            .iter()
            .any(|item| item.as_str() == code),
        medulla_decision_types::decision::harness_contrast::HarnessContrastErrorCode::ALL
            .iter()
            .any(|item| item.as_str() == code),
        medulla_catalog_types::graph_schema::GraphSchemaErrorCode::ALL
            .iter()
            .any(|item| item.as_str() == code),
        medulla_catalog_types::connector_pack::result::PackWriteErrorCode::ALL
            .iter()
            .any(|item| item.as_str() == code),
        medulla_decision_policy_types::solve::SolveErrorCode::ALL
            .iter()
            .any(|item| item.as_str() == code),
        medulla_result_types::evidence_forest::ForestErrorCode::ALL
            .iter()
            .any(|item| item.as_str() == code),
        medulla_result_types::retrieval_verdict::RetrievalErrorCode::ALL
            .iter()
            .any(|item| item.as_str() == code),
        medulla_decision_types::decision::context_package::ContextPackageErrorCode::ALL
            .iter()
            .any(|item| item.as_str() == code),
        medulla_result_types::source_query::SourceQueryError::ALL
            .iter()
            .any(|item| item.code() == code),
        medulla_agent_types::agent_component::facts::PROMPT_REFUSALS.contains(&code),
        medulla_agent_types::agent_component::PROMPT_SERVED_REFUSALS.contains(&code),
        medulla_agent_types::agent_component::AGENT_PROMPT_RETIRED == code,
        medulla_agent_types::agent_component::AGENT_LIMITS_TIGHTENED == code,
        medulla_types::numeric_kernel::KernelCode::ALL
            .iter()
            .any(|item| item.as_str() == code),
        medulla_ingestion_types::ingest_rules::IngestRefusal::CODES.contains(&code),
        medulla_types::process_import::REFUSALS.contains(&code),
        medulla_types::process_import::COMPILE_REFUSALS.contains(&code),
        medulla_types::process_import::EXPORT_REFUSALS.contains(&code),
        // The decision plane's family and module refusal tables.
        medulla_decision_types::decision::code_registry::resolve(code).is_some(),
    ]
    .into_iter()
    .any(|known| known)
}

/// Classify a refusal for `Response::err` without hiding a code it already
/// carries. A declared `CODE: detail` keeps its code with `context` placed
/// before the detail; a bare declared code passes through unchanged; free text
/// is reported under `default` with `context` kept as its human prefix.
pub fn classify_refusal(default: &str, context: &str, refusal: &str) -> String {
    match refusal.split_once(": ") {
        Some((code, detail)) if declared_error_code(code) => format!("{code}: {context}{detail}"),
        _ if declared_error_code(refusal) => refusal.to_string(),
        _ => format!("{default}: {context}{refusal}"),
    }
}

#[cfg(test)]
mod tests {
    use super::{classify_refusal, declared_error_code};

    #[test]
    fn classify_refusal_keeps_declared_codes_and_classifies_free_text() {
        assert_eq!(
            classify_refusal(
                "INVALID_ARGUMENT",
                "SQL error: ",
                "ACCESS_DENIED: table hidden"
            ),
            "ACCESS_DENIED: SQL error: table hidden"
        );
        assert_eq!(
            classify_refusal("INVALID_ARGUMENT", "SQL error: ", "ACCESS_DENIED"),
            "ACCESS_DENIED"
        );
        assert_eq!(
            classify_refusal("INVALID_ARGUMENT", "SQL error: ", "table t does not exist"),
            "INVALID_ARGUMENT: SQL error: table t does not exist"
        );
        assert_eq!(
            classify_refusal("INTERNAL", "", "Not A Code: boom"),
            "INTERNAL: Not A Code: boom"
        );
    }

    /// A refusal is served as its wire token, and the served boundary keeps only
    /// tokens the engine declares: an undeclared one would reach the caller as an
    /// unclassified internal error.
    #[test]
    fn every_refusal_is_reported_as_a_declared_wire_code() {
        // The codes their rows name outside the `IDENTITY_` family
        // (MEDULLA-IDENTITY-R003.4 mode transitions, R709 session liveness,
        // R003.6 stale session epoch, R702 policy bundle binding, MEDULLA-ENGINE-PARITY-R007.4
        // wire login grant and revoke).
        const NAMED_OUTSIDE_FAMILY: [&str; 14] = [
            "MODE_TRANSITION_FORBIDDEN",
            "SESSION_REFERENCE_UNKNOWN",
            "SESSION_EPOCH_STALE",
            "POLICY_SCOPE_BOUND",
            "POLICY_SELF_AUTHORIZATION",
            "WIRE_LOGIN_EXISTS",
            "WIRE_LOGIN_UNKNOWN",
            "OWNERSHIP_LAST_ADMIN",
            "OWNERSHIP_WIDENS_TENANT",
            "OWNERSHIP_NO_ROLLBACK",
            "MFA_CODE_REPLAYED",
            "MFA_CODE_INVALID",
            "MFA_LOCKED",
            "MFA_ENROLLMENT_REQUIRED",
        ];
        for refusal in medulla_identity_core_types::identity::IdentityRefusal::ALL {
            let code = refusal.to_string();
            assert!(
                code.starts_with("IDENTITY_") || NAMED_OUTSIDE_FAMILY.contains(&code.as_str()),
                "{code}"
            );
            assert!(declared_error_code(&code), "{code}");
        }
    }

    #[test]
    fn usage_ledger_refusals_reach_the_wire_with_their_code() {
        // spec: MEDULLA-DECISION-ENGINE-R801.8
        for code in medulla_decision_types::decision::usage::REFUSALS {
            assert!(declared_error_code(code.as_str()), "{}", code.as_str());
        }
    }

    #[test]
    fn served_prompt_family_refusals_reach_the_wire_with_their_code() {
        // spec: MEDULLA-TYPED-PACKS-R001.8, MEDULLA-TYPED-PACKS-R002.10,
        // MEDULLA-TYPED-PACKS-R002.13, MEDULLA-TYPED-PACKS-R094.6
        for code in medulla_agent_types::agent_component::PROMPT_SERVED_REFUSALS {
            assert!(declared_error_code(code), "{code}");
        }
    }
}
