//! The `command_config` question family (MEDULLA-DECISION-ENGINE-R148.3).
//!
//! A command's settings live in the graph as `CommandConfigSchema` and
//! `CommandMode` nodes (the node's `type` property is its label). The caller
//! names the graph in the `graph` param; the view is opened through the graph
//! ACL and the row-level filter before any node is read, and a node that names
//! another tenant in `tenant_id` is never read. The family picks the mode with
//! `select_mode` (the requested `mode_id`, else the `mode.default_mode_id`
//! ordinal), builds its config against the schema with `build_config` and
//! answers an advisory with `mode:<id>` and `config:<digest>`. The full
//! `ModeDecision` is kept in a premise. `Decide` is evaluate-only and writes
//! nothing.

use medulla_decision_statistical_types::decision::knobs::KnobValue;
use medulla_graph_core::graph::GraphView;
use medulla_method_contract::contract::Digest256;
use medulla_types::evidence_class::EvidenceClass;
use {
    medulla_decision_statistical_types::decision::command_config::build_config,
    medulla_decision_statistical_types::decision::command_config::select_mode,
    medulla_decision_statistical_types::decision::command_config::CommandConfigSchema,
    medulla_decision_statistical_types::decision::command_config::CommandMode,
    medulla_decision_statistical_types::decision::command_config::FieldType,
    medulla_decision_statistical_types::decision::command_config::ModeDecision,
    medulla_decision_statistical_types::decision::command_config::ModeRefusal,
    medulla_decision_statistical_types::decision::command_config::COMMAND_CONFIG_SCHEMA_VERSION,
    medulla_decision_statistical_types::decision::command_config::KNOBS,
};
use {
    medulla_decision_statistical_types::decision::record::premise::PremiseClass,
    medulla_decision_statistical_types::decision::record::premise::PremiseRef,
    medulla_decision_statistical_types::decision::DecisionPolicy,
    medulla_decision_types::decision::record::ResolutionKind,
};
use {
    medulla_decision_statistical_types::decision::statistical::question_kind::QuestionKind,
    medulla_decision_types::decision::statistical::DecideRequest,
    medulla_decision_types::decision::statistical::StatisticalOutcome,
};

use medulla_handler_decide_ladder::decide::stat_support::filtered_view;
use {
    medulla_handler_decide_ladder::decide::stat_executor::Executed,
    medulla_handler_decide_ladder::decide::stat_executor::ExecutionContext,
    medulla_handler_decide_ladder::decide::stat_executor::FamilyPremise,
    medulla_handler_decide_ladder::decide::stat_executor::FamilyPremiseSource,
};

use medulla_handler_decide_ladder::decide::family::DecisionFamily;
use {
    medulla_handler_decide_ladder::decide::family::support::abstained,
    medulla_handler_decide_ladder::decide::family::support::advisory,
    medulla_handler_decide_ladder::decide::family::support::int_param,
    medulla_handler_decide_ladder::decide::family::support::invalid,
    medulla_handler_decide_ladder::decide::family::support::single_option,
    medulla_handler_decide_ladder::decide::family::support::text_param,
};

/// The one declared option: the mode decision.
pub const MODE_OPTION: &str = "mode";
const PARAM_GRAPH: &str = "graph";
const MODE_LABEL: &str = "CommandMode";
const SCHEMA_LABEL: &str = "CommandConfigSchema";

/// The family of the `command_config` question kind.
pub struct CommandConfigFamily;

/// Open the graph a command-config question names before any read, through
/// the caller's row-level filter.
pub async fn command_view(
    state: &std::sync::Arc<tokio::sync::RwLock<medulla_server_api::state::ServerState>>,
    verified: &medulla_server_request_identity::authority_context::VerifiedRequestContext,
    request: &DecideRequest,
) -> Result<GraphView, String> {
    let graph = text_param(request, PARAM_GRAPH)?
        .filter(|graph| !graph.trim().is_empty())
        .ok_or_else(|| invalid("a command_config question requires a graph param"))?;
    filtered_view(state, verified, graph).await
}

/// The nodes of `label` the tenant may read, decoded as `T`: a node naming
/// another tenant is skipped, and so is a node that does not hold the record's
/// shape. Ordered by node id.
fn nodes_of<T: serde::de::DeserializeOwned>(
    view: &GraphView,
    label: &str,
    tenant: &str,
) -> Vec<(String, T)> {
    let mut found: Vec<(String, T)> = view
        .node_properties
        .keys()
        .filter_map(|id| {
            let mut row = view.node_row_object(id)?;
            if row.get("type").and_then(serde_json::Value::as_str) != Some(label) {
                return None;
            }
            row.remove("type");
            // The engine stamps `tenant` and `_owner_id` on every node a verified writer
            // creates (MEDULLA-IDENTITY-R760.6), and `tx_from` on every node a served write
            // creates; the record structs refuse unknown fields.
            row.remove("tenant");
            row.remove("_owner_id");
            row.remove("tx_from");
            let owner = row.remove("tenant_id");
            if owner
                .as_ref()
                .and_then(serde_json::Value::as_str)
                .is_some_and(|owner| owner != tenant)
            {
                return None;
            }
            let record = serde_json::from_value(serde_json::Value::Object(row)).ok()?;
            Some((id.clone(), record))
        })
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

/// A premise true by the definition of the stored mode or schema, bound to the policy in force.
fn definition(subject: &'static str, fact: String) -> FamilyPremise {
    FamilyPremise {
        subject: subject.into(),
        fact,
        class: PremiseClass::Definition,
        source: FamilyPremiseSource::Policy,
    }
}

/// The subject of the per-rule validation premises; the hook appends `:<rule>`.
const VALIDATION_SUBJECT: &str = "command_config.validation";

/// The type name a validation rule checks a setting against.
fn type_name(field: FieldType) -> &'static str {
    match field {
        FieldType::Int => "int",
        FieldType::Text => "text",
        FieldType::Bool => "bool",
    }
}

fn observation(subject: &'static str, fact: String, node_id: &str) -> FamilyPremise {
    FamilyPremise {
        subject: subject.into(),
        fact,
        class: PremiseClass::Observation,
        source: FamilyPremiseSource::Observation(node_id.to_string()),
    }
}

fn conclude_mode(
    request: &DecideRequest,
    tenant: &str,
    policy: &DecisionPolicy,
    view: &GraphView,
) -> Result<Executed, String> {
    let requested = text_param(request, "mode_id")?;
    let expected_revision = int_param(request, "expected_mode_revision")?;
    let expected_digest = text_param(request, "expected_config_digest")?;
    let default_ordinal = match policy.knob(&KNOBS[0]) {
        KnobValue::Integer(value) => u32::try_from(value).unwrap_or(0),
        _ => 0,
    };

    let modes = nodes_of::<CommandMode>(view, MODE_LABEL, tenant);
    let table: Vec<CommandMode> = modes.iter().map(|(_, mode)| mode.clone()).collect();
    let refuse = |refusal: ModeRefusal| Ok(abstained(QuestionKind::CommandConfig, &refusal));
    let mode = match select_mode(&table, requested, default_ordinal) {
        Ok(mode) => mode,
        Err(refusal) => return refuse(refusal),
    };
    let mode_node = modes
        .iter()
        .find(|(_, held)| held.mode_id == mode.mode_id)
        .map(|(id, _)| id.clone())
        .unwrap_or_default();
    if let Some(expected) = expected_revision {
        if u64::try_from(expected).ok() != Some(mode.mode_revision) {
            return refuse(ModeRefusal::RevisionStale {
                detail: format!(
                    "mode {} is at revision {}, not the expected {expected}",
                    mode.mode_id, mode.mode_revision
                ),
            });
        }
    }

    // The newest revision of the mode's schema.
    let schemas = nodes_of::<CommandConfigSchema>(view, SCHEMA_LABEL, tenant);
    let Some((_, schema)) = schemas
        .iter()
        .filter(|(_, schema)| schema.schema_id == mode.schema_id)
        .max_by_key(|(_, schema)| schema.revision)
    else {
        return refuse(ModeRefusal::SchemaUnknown {
            detail: format!(
                "mode {} names schema {}, which the graph does not hold",
                mode.mode_id, mode.schema_id
            ),
        });
    };
    let config = match build_config(mode, schema) {
        Ok(config) => config,
        Err(refusal) => return refuse(refusal),
    };
    let digest = config.config_digest.to_hex();
    if let Some(expected) = expected_digest {
        if expected != digest {
            return refuse(ModeRefusal::DigestMismatch {
                detail: format!("config digest {digest} is not the expected {expected}"),
            });
        }
    }
    let decision = ModeDecision {
        schema_version: COMMAND_CONFIG_SCHEMA_VERSION,
        mode_id: mode.mode_id.clone(),
        mode_revision: mode.mode_revision,
        config,
        schema_digest: Digest256::sha256(&serde_json::to_vec(schema).map_err(|e| e.to_string())?),
    };
    let decision_json = serde_json::to_string(&decision).map_err(|e| e.to_string())?;

    let mut executed = advisory(vec![
        format!("mode:{}", decision.mode_id),
        format!("config:{digest}"),
    ])?;
    let settings_hash =
        Digest256::sha256(&serde_json::to_vec(&mode.settings).map_err(|e| e.to_string())?).to_hex();
    executed.family_premises = vec![
        definition(
            "command_config.mode",
            format!(
                "command_config:mode={}@{}",
                decision.mode_id, decision.mode_revision
            ),
        ),
        definition(
            "command_config.schema",
            format!(
                "command_config:schema={}@{}#{}",
                schema.schema_id,
                schema.revision,
                decision.schema_digest.to_hex()
            ),
        ),
        observation(
            "command_config.config_digest",
            format!("command_config:config_digest={digest}"),
            &mode_node,
        ),
        observation(
            "command_config.settings_hash",
            format!("command_config:settings_hash={settings_hash}"),
            &mode_node,
        ),
        observation(
            "command_decision",
            format!("command_config:decision={decision_json}"),
            &mode_node,
        ),
    ];
    // One validation premise per schema rule the build applied: a setting's presence and its
    // type, in field order (the build refused before this point if any rule failed).
    executed
        .family_premises
        .extend(schema.fields.iter().map(|(field, expected)| FamilyPremise {
            subject: VALIDATION_SUBJECT.into(),
            fact: format!("{field}={}", type_name(*expected)),
            class: PremiseClass::Proof,
            source: FamilyPremiseSource::Policy,
        }));
    Ok(executed)
}

impl DecisionFamily for CommandConfigFamily {
    fn validate_candidates(
        &self,
        options: &[medulla_decision_statistical_types::decision::statistical::declared::DeclaredOption],
        _principal: &str,
    ) -> Result<(), String> {
        single_option(options, MODE_OPTION)
    }

    fn constraints(&self, request: &DecideRequest) -> Result<(), String> {
        text_param(request, "mode_id")?;
        int_param(request, "expected_mode_revision")?;
        text_param(request, "expected_config_digest")?;
        Ok(())
    }

    fn conclude(
        &self,
        ctx: &ExecutionContext,
        request: &DecideRequest,
        policy: &DecisionPolicy,
        graph_view: Option<&GraphView>,
    ) -> Option<Result<Executed, String>> {
        let Some(view) = graph_view else {
            return Some(Err(invalid(
                "a command_config question reads the graph its graph param names",
            )));
        };
        Some(conclude_mode(request, ctx.tenant_id, policy, view))
    }

    fn premises(
        &self,
        _request: &DecideRequest,
        executed: &Executed,
        policy_digest: &str,
    ) -> Vec<PremiseRef> {
        executed
            .family_premises
            .iter()
            .map(|premise| {
                let mut sealed = premise.seal(policy_digest);
                if premise.subject == VALIDATION_SUBJECT {
                    // The internal fact is `<rule>=<type>`; the sealed premise is named by its rule.
                    let (rule, _) = premise.fact.split_once('=').unwrap_or((&premise.fact, ""));
                    sealed.subject = format!("{VALIDATION_SUBJECT}:{rule}");
                    sealed.fact = format!("command_config:validation:{}", premise.fact);
                }
                sealed
            })
            .collect()
    }

    fn resolution_kind(&self, outcome: &StatisticalOutcome) -> Option<ResolutionKind> {
        matches!(outcome, StatisticalOutcome::Advisory { .. }).then_some(ResolutionKind::Constraint)
    }

    fn evidence_class(&self, outcome: &StatisticalOutcome) -> Option<EvidenceClass> {
        matches!(outcome, StatisticalOutcome::Advisory { .. }).then_some(EvidenceClass::Observation)
    }
}
