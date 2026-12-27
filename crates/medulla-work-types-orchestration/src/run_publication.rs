//! Who writes the state of a run: its plan and its checkpoints (MEDULLA-IDENTITY-R760.41).

/// What the caller of a publication is to the run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunPublisher {
    /// The submitter of the run itself.
    Submitter,
    /// The process that claimed the run for its submitter.
    For {
        /// The principal the run is worked for.
        submitter: String,
        /// The delegation the run was admitted under.
        delegation_id: Option<String>,
    },
}

/// The caller of a publication as the rows keep it.
#[derive(Clone)]
pub struct PublishingCaller {
    /// The principal of the request.
    pub principal: String,
    /// The persistence id a claim keeps.
    pub claimant: String,
}
