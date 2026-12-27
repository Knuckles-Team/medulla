//! The closed registry of work-item kinds the engine admits
//! (MEDULLA-UNIFIED-DATA-PLANE-R766).

use serde::{Deserialize, Serialize};

/// The closed registry of work-item kinds the engine admits
/// (MEDULLA-UNIFIED-DATA-PLANE-R766). Every wire string is the one submitted
/// before the registry existed; a rename would be a wire change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum WorkItemKind {
    /// A browser-control session step.
    #[serde(rename = "browser.control")]
    BrowserControl,
    /// A failure-cluster analysis.
    #[serde(rename = "failure_cluster")]
    FailureCluster,
    /// A remediation of a recorded gap.
    #[serde(rename = "gap_remediation")]
    GapRemediation,
    /// An authenticated replay test.
    #[serde(rename = "authenticated-replay-test")]
    AuthenticatedReplayTest,
    /// Web research submitted by the `research.web` operation.
    #[serde(rename = "research_web")]
    ResearchWeb,
    /// A host start.
    #[serde(rename = "host.start")]
    HostStart,
    /// A delegated agent run (`DelegationRequest.kind`).
    #[serde(rename = "agent.execute")]
    AgentExecute,
    /// One agent turn on the durable agent-turn queue (`agent_turn`).
    #[serde(rename = "agent_turn")]
    AgentTurn,
    /// One governed effect reserved by the arbora effect journal.
    #[serde(rename = "arbora.effect")]
    ArboraEffect,
    /// One orchestrated agent task or plan run admitted by arbora.
    #[serde(rename = "orchestrator_task")]
    OrchestratorTask,
    /// One message admitted to an active child conversation.
    #[serde(rename = "child_input")]
    ChildInput,
    /// One durable tool task request.
    #[serde(rename = "tool_task")]
    ToolTask,
    /// One push notification delivery of an agent-to-agent task update.
    #[serde(rename = "a2a_push")]
    A2aPush,
    /// One workflow run started through the served operator surface.
    #[serde(rename = "workflow.run")]
    WorkflowRun,
    /// One persisted fleet scale intent.
    #[serde(rename = "scale_intent")]
    ScaleIntent,
    /// One revision of a persisted fleet scale intent.
    #[serde(rename = "scale_intent_revision")]
    ScaleIntentRevision,
    /// One governed browser-local WebMCP call; distinct from the `browser.control` session step.
    #[serde(rename = "browser.control.call")]
    BrowserControlCall,
    /// One contact delivery admitted by the web interface host.
    #[serde(rename = "webui.contact.delivery")]
    WebuiContactDelivery,
    /// The lease under which one consumer takes in the messages of a messaging channel.
    #[serde(rename = "messaging_intake_lease")]
    MessagingIntakeLease,
    /// One connector source sync run.
    #[serde(rename = "arbora.ingest.source_sync")]
    IngestSourceSync,
    /// One ingest submission.
    #[serde(rename = "arbora.ingest.submission")]
    IngestSubmission,
    /// The lifecycle of one development lane, which its reservation names.
    #[serde(rename = "lane.lifecycle")]
    LaneLifecycle,
    /// The cleanup of one development lane.
    #[serde(rename = "lane.cleanup")]
    LaneCleanup,
    /// The classical stage of the enrichment after a repository was indexed.
    #[serde(rename = "enrichment.classical")]
    EnrichmentClassical,
    /// The embedding stage of the same enrichment.
    #[serde(rename = "enrichment.embed")]
    EnrichmentEmbed,
    /// The language model stage of the same enrichment.
    #[serde(rename = "enrichment.llm")]
    EnrichmentLlm,
}

impl WorkItemKind {
    /// Every admitted kind, in registry order.
    pub const REGISTRY: [WorkItemKind; 26] = [
        Self::BrowserControl,
        Self::FailureCluster,
        Self::GapRemediation,
        Self::AuthenticatedReplayTest,
        Self::ResearchWeb,
        Self::HostStart,
        Self::AgentExecute,
        Self::AgentTurn,
        Self::ArboraEffect,
        Self::OrchestratorTask,
        Self::ChildInput,
        Self::ToolTask,
        Self::A2aPush,
        Self::WorkflowRun,
        Self::ScaleIntent,
        Self::ScaleIntentRevision,
        Self::BrowserControlCall,
        Self::WebuiContactDelivery,
        Self::MessagingIntakeLease,
        Self::IngestSourceSync,
        Self::IngestSubmission,
        Self::LaneLifecycle,
        Self::LaneCleanup,
        Self::EnrichmentClassical,
        Self::EnrichmentEmbed,
        Self::EnrichmentLlm,
    ];

    /// The wire string of this kind.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BrowserControl => "browser.control",
            Self::FailureCluster => "failure_cluster",
            Self::GapRemediation => "gap_remediation",
            Self::AuthenticatedReplayTest => "authenticated-replay-test",
            Self::ResearchWeb => medulla_work_types_orchestration::host_start::RESEARCH_WEB_KIND,
            Self::HostStart => medulla_work_types_orchestration::host_start::HOST_START_KIND,
            Self::AgentExecute => "agent.execute",
            Self::AgentTurn => "agent_turn",
            Self::ArboraEffect => "arbora.effect",
            Self::OrchestratorTask => "orchestrator_task",
            Self::ChildInput => "child_input",
            Self::ToolTask => "tool_task",
            Self::A2aPush => "a2a_push",
            Self::WorkflowRun => "workflow.run",
            Self::ScaleIntent => "scale_intent",
            Self::ScaleIntentRevision => "scale_intent_revision",
            Self::BrowserControlCall => "browser.control.call",
            Self::WebuiContactDelivery => "webui.contact.delivery",
            Self::MessagingIntakeLease => "messaging_intake_lease",
            Self::IngestSourceSync => "arbora.ingest.source_sync",
            Self::IngestSubmission => "arbora.ingest.submission",
            Self::LaneLifecycle => "lane.lifecycle",
            Self::LaneCleanup => "lane.cleanup",
            Self::EnrichmentClassical => "enrichment.classical",
            Self::EnrichmentEmbed => "enrichment.embed",
            Self::EnrichmentLlm => "enrichment.llm",
        }
    }

    /// Look a wire string up in the registry; an unknown kind is `None`.
    pub fn from_wire(kind: &str) -> Option<Self> {
        Self::REGISTRY
            .into_iter()
            .find(|candidate| candidate.as_str() == kind)
    }
}
