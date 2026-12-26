//! A bulk RDF write parsed per chunk and committed once (MEDULLA-FEDERATED-QUERY-R747).
//!
//! A request frame is capped, so a body larger than one frame is sent as ordered chunks.
//! Each chunk is parsed when it arrives and kept as a staged batch of parsed triples in a
//! durable staging area; the commit builds the new graph content from the batches, checks
//! it and persists its row delta through the staged graph commit of
//! MEDULLA-DURABLE-KERNEL-R879. The body is never assembled and no whole-graph image is
//! sealed.
//!
//! A stage is an explicit state machine ([`RdfStageState`]); [`RdfStageState::apply`] is
//! the only transition function. The staging area is one directory per principal and stage
//! under the persist directory with one small state record. The bytes of the stage, one file per
//! staged batch and the carried partial line, lie under the staging directory of the store,
//! which a start of the engine empties. The running SHA-256 of the chunk bytes lives in memory, so an
//! open stage does not survive a restart of the engine: its next call refuses
//! `RDF_STAGE_NOT_FOUND` and the caller opens a new stage.

mod parts;
mod segments;
mod served;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use medulla_kernel::lock_recovery::LockRecovery;
use medulla_server_mutation::mutation_batch::create_private;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub use served::{
    handle_rdf_stage_chunk, handle_rdf_stage_commit, StageChunkCall, StageCommitCall,
};

/// The state of one stage (MEDULLA-FEDERATED-QUERY-R747.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RdfStageState {
    /// Chunks may still be appended.
    Open,
    /// The commit began; the stage is verified.
    Sealed,
    /// The commit wrote its graph version.
    Committed,
    /// The stage was refused, aborted or expired; its bytes are deleted.
    Aborted,
}

/// An event on a stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RdfStageEvent {
    /// One chunk is appended.
    Chunk,
    /// The commit begins (`Open`) or lands (`Sealed`).
    Commit,
    /// The stage is aborted, or its commit refused.
    Abort,
    /// An open stage outlived its time to live.
    Expire,
}

/// A state and event pair no transition covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RdfStageTransitionRefused {
    /// The state the event met.
    pub state: RdfStageState,
    /// The refused event.
    pub event: RdfStageEvent,
}

impl RdfStageState {
    /// The one transition function: `Open` takes a chunk, begins a commit (`Sealed`), aborts
    /// or expires (`Aborted`); `Sealed` lands (`Committed`) or aborts. Every other pair
    /// refuses.
    pub fn apply(self, event: RdfStageEvent) -> Result<Self, RdfStageTransitionRefused> {
        use RdfStageEvent as E;
        use RdfStageState as S;
        match (self, event) {
            (S::Open, E::Chunk) => Ok(S::Open),
            (S::Open, E::Commit) => Ok(S::Sealed),
            (S::Sealed, E::Commit) => Ok(S::Committed),
            (S::Open | S::Sealed, E::Abort) | (S::Open, E::Expire) => Ok(S::Aborted),
            (state, event) => Err(RdfStageTransitionRefused { state, event }),
        }
    }
}

/// A refused stage call: the wire code and the text after it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RdfStageRefusal {
    /// The `ServerErrorCode` wire name.
    pub code: &'static str,
    /// The detail after the code.
    pub detail: String,
}

impl RdfStageRefusal {
    pub(crate) fn new(code: &'static str, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: detail.into(),
        }
    }

    /// The error text `CODE: detail`.
    pub fn message(&self) -> String {
        format!("{}: {}", self.code, self.detail)
    }
}

fn illegal(refused: RdfStageTransitionRefused) -> RdfStageRefusal {
    RdfStageRefusal::new(
        "RDF_STAGE_STATE_ILLEGAL",
        format!(
            "event {:?} is not legal in state {:?}",
            refused.event, refused.state
        ),
    )
}

/// The limits one stage call runs under (the knobs of MEDULLA-FEDERATED-QUERY-R747.1).
#[derive(Debug, Clone, Copy)]
pub struct RdfStageLimits {
    /// `rdf_stage_chunk_max_bytes`.
    pub chunk_max_bytes: u64,
    /// `rdf_stage_total_max_bytes`.
    pub total_max_bytes: u64,
    /// `rdf_stage_ttl_secs`.
    pub ttl_secs: u64,
}

impl RdfStageLimits {
    /// The limits the resolved knobs carry.
    pub fn from_knobs() -> Self {
        let knobs = medulla_server_api_knob_config::knob_config::knobs();
        Self {
            chunk_max_bytes: knobs.rdf_stage_chunk_max_bytes,
            total_max_bytes: knobs.rdf_stage_total_max_bytes,
            ttl_secs: knobs.rdf_stage_ttl_secs,
        }
    }
}

/// The most bytes of one partial statement line carried from a chunk to the next.
const CARRY_MAX_BYTES: usize = 1 << 20;

/// The two line-oriented media types: only they split on statement boundaries.
const LINE_ORIENTED: [&str; 2] = ["application/n-triples", "application/n-quads"];

/// The persisted record of one stage.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct StageRecord {
    state: RdfStageState,
    graph: String,
    media_type: String,
    chunks: u32,
    batches: u32,
    triples: u64,
    staged_bytes: u64,
    created_secs: u64,
}

/// One chunk of a stage.
#[derive(Debug, Clone, Copy)]
pub struct ChunkInput<'a> {
    /// The caller-chosen stage name.
    pub stage_id: &'a str,
    /// The position of the chunk; it must equal the chunks held.
    pub seq: u32,
    /// The graph the stage writes (the request graph of the chunk).
    pub graph: &'a str,
    /// The media type of the stage.
    pub media_type: &'a str,
    /// The chunk bytes.
    pub body: &'a [u8],
}

/// What a chunk left held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StageHeld {
    /// Chunks held.
    pub chunks: u32,
    /// Bytes of staged parsed batches held.
    pub bytes: u64,
}

/// A verified stage the commit builds its graph from.
#[derive(Debug)]
pub struct SealedStage {
    /// The graph the stage writes.
    pub graph: String,
    /// The staged batch files, in order.
    pub batches: Vec<PathBuf>,
    /// Where the commit keeps its own files; it goes with the bytes of the stage.
    pub directory: PathBuf,
    /// Bytes of the batches.
    pub bytes: u64,
    /// Triples held across the batches.
    pub triples: u64,
    /// The SHA-256 the chunks hashed to.
    pub sha256: String,
    /// Held until the commit is over.
    pub closing: Closing,
}

/// The hold of one commit on its stage. While it lives no other call of this run closes the
/// stage; it ends with the commit, however that ends.
#[derive(Debug)]
pub struct Closing(PathBuf);

impl Closing {
    /// `None` while another call holds the stage.
    fn take(dir: PathBuf) -> Option<Self> {
        // Dropping a hold gives the stage back, so none is made for a stage another call holds.
        let free = closing().insert(dir.clone());
        free.then(|| Self(dir))
    }
}

impl Drop for Closing {
    fn drop(&mut self) {
        closing().remove(&self.0);
    }
}

/// One writer at a time inside the process: stage calls are short file operations.
static STAGE_LOCK: Mutex<()> = Mutex::new(());

fn lock() -> std::sync::MutexGuard<'static, ()> {
    STAGE_LOCK.lock_recovering("rdf stage writer lock")
}

/// The running SHA-256 of each open stage, keyed by its directory.
fn digests() -> std::sync::MutexGuard<'static, HashMap<PathBuf, Sha256>> {
    static DIGESTS: OnceLock<Mutex<HashMap<PathBuf, Sha256>>> = OnceLock::new();
    DIGESTS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock_or_panic("rdf stage running digests")
}

/// The stages a commit of this run of the engine has sealed and not closed.
fn closing() -> std::sync::MutexGuard<'static, HashSet<PathBuf>> {
    static CLOSING: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();
    CLOSING
        .get_or_init(|| Mutex::new(HashSet::new()))
        .lock_recovering("rdf stage commits under way")
}

/// The staging root under a persist directory.
pub fn stage_root(persist_dir: &Path) -> PathBuf {
    persist_dir.join("rdf-stage")
}

fn stage_dir(root: &Path, principal: &str, stage_id: &str) -> PathBuf {
    let principal: String = principal
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    root.join(principal)
        .join(hex::encode(Sha256::digest(stage_id.as_bytes())))
}

/// Where the bytes of the stage `dir` (`<root>/<principal>/<stage>`) lie: the same path under
/// the `staging` directory beside the root, which the store empties when it opens.
fn bytes_dir(dir: &Path) -> PathBuf {
    let name = |level: usize| {
        dir.ancestors()
            .nth(level)
            .and_then(Path::file_name)
            .unwrap_or_default()
    };
    dir.ancestors()
        .nth(3)
        .unwrap_or(dir)
        .join("staging")
        .join(name(2))
        .join(name(1))
        .join(name(0))
}

fn batch_path(dir: &Path, index: u32) -> PathBuf {
    bytes_dir(dir).join(format!("batch-{index:08}"))
}

fn carry_path(dir: &Path) -> PathBuf {
    bytes_dir(dir).join("carry.bin")
}

fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    create_private(path)?.write_all(bytes)
}

fn essence(media_type: &str) -> String {
    media_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
}

fn io_refusal(error: std::io::Error) -> RdfStageRefusal {
    RdfStageRefusal::new(
        "RDF_STAGE_NOT_FOUND",
        format!("the staging area failed: {error}"),
    )
}

fn not_held(stage_id: &str) -> RdfStageRefusal {
    RdfStageRefusal::new(
        "RDF_STAGE_NOT_FOUND",
        format!("stage `{stage_id}` is not held"),
    )
}

fn read_record(dir: &Path) -> Result<Option<StageRecord>, RdfStageRefusal> {
    match std::fs::read(dir.join("state.json")) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|error| RdfStageRefusal::new("RDF_STAGE_NOT_FOUND", format!("{error}"))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(io_refusal(error)),
    }
}

fn write_record(dir: &Path, record: &StageRecord) -> Result<(), RdfStageRefusal> {
    let bytes = serde_json::to_vec(record)
        .map_err(|error| RdfStageRefusal::new("RDF_STAGE_STATE_ILLEGAL", error.to_string()))?;
    let temp = dir.join("state.json.tmp");
    write_private(&temp, &bytes)
        .and_then(|()| std::fs::rename(&temp, dir.join("state.json")))
        .map_err(io_refusal)
}

fn read_carry(dir: &Path) -> Result<Vec<u8>, RdfStageRefusal> {
    match std::fs::read(carry_path(dir)) {
        Ok(bytes) => Ok(bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(io_refusal(error)),
    }
}

/// Move a stage to `Aborted` and delete its bytes; the state record stays until it expires.
fn abort_dir(dir: &Path, mut record: StageRecord) -> Result<(), RdfStageRefusal> {
    record.state = record.state.apply(RdfStageEvent::Abort).map_err(illegal)?;
    delete_bytes(dir, &mut record);
    write_record(dir, &record)
}

fn delete_bytes(dir: &Path, record: &mut StageRecord) {
    let _ = std::fs::remove_dir_all(bytes_dir(dir));
    digests().remove(dir);
    record.batches = 0;
    record.staged_bytes = 0;
}

/// Delete every stage of every principal under `root` that is older than the time to live:
/// an open stage expires first (`Open` to `Aborted`), then its directory goes. A sealed stage
/// stays until its commit, or the ledger after a stop, says how it ended.
pub fn expire_stale(root: &Path, now_secs: u64, ttl_secs: u64) {
    let _guard = lock();
    let Ok(principals) = std::fs::read_dir(root) else {
        return;
    };
    for principal in principals.flatten() {
        let Ok(stages) = std::fs::read_dir(principal.path()) else {
            continue;
        };
        for stage in stages.flatten() {
            let dir = stage.path();
            let stale = match read_record(&dir) {
                Ok(Some(record)) => {
                    record.state != RdfStageState::Sealed
                        && now_secs.saturating_sub(record.created_secs) >= ttl_secs
                }
                _ => true,
            };
            if stale {
                digests().remove(&dir);
                let _ = std::fs::remove_dir_all(bytes_dir(&dir));
                let _ = std::fs::remove_dir_all(&dir);
            }
        }
    }
}

/// Parse the complete lines of one chunk and return them as one N-Triples batch with the
/// triple count. A parse refusal names its code and no triple of the text.
fn parse_batch(
    media_type: &str,
    graph: &str,
    text: &str,
) -> Result<(String, u64), RdfStageRefusal> {
    let refuse = |code: &'static str, detail: String| RdfStageRefusal::new(code, detail);
    let triples = medulla_server_blob::sparql_http::parse_rdf_body(media_type, text, graph)
        .map_err(|refusal| {
            let message = refusal.message();
            let detail = message
                .split_once(": ")
                .map_or(message.clone(), |(_, rest)| rest.to_string());
            refuse(refusal.code(), detail)
        })?;
    let count = triples.len() as u64;
    let ntriples = medulla_rdf::mapping::to_ntriples(&triples)
        .map_err(|error| refuse("RDF_PARSE_FAILED", error))?;
    Ok((ntriples, count))
}

/// Split the carried bytes plus a chunk at the last newline: the complete lines, and the
/// partial trailing line that waits for the next chunk.
fn split_lines(mut held: Vec<u8>, body: &[u8]) -> Result<(String, Vec<u8>), RdfStageRefusal> {
    held.extend_from_slice(body);
    let cut = held
        .iter()
        .rposition(|byte| *byte == b'\n')
        .map_or(0, |at| at + 1);
    let rest = held.split_off(cut);
    if rest.len() > CARRY_MAX_BYTES {
        return Err(RdfStageRefusal::new(
            "RDF_PARSE_FAILED",
            format!("a statement line passes {CARRY_MAX_BYTES} bytes without a line end"),
        ));
    }
    let complete = String::from_utf8(held)
        .map_err(|_| RdfStageRefusal::new("RDF_PARSE_FAILED", "the chunk is not valid UTF-8"))?;
    Ok((complete, rest))
}

/// Keep one parsed batch under the stage: the file, the counts and the byte bound.
fn keep_batch(
    dir: &Path,
    record: &mut StageRecord,
    limits: RdfStageLimits,
    batch: Option<(String, u64)>,
) -> Result<(), RdfStageRefusal> {
    let Some((text, count)) = batch else {
        return Ok(());
    };
    if record.staged_bytes + text.len() as u64 > limits.total_max_bytes {
        return Err(RdfStageRefusal::new(
            "RDF_BODY_TOO_LARGE",
            format!(
                "a stage may hold {} bytes of parsed batches (knob rdf_stage_total_max_bytes)",
                limits.total_max_bytes
            ),
        ));
    }
    write_private(&batch_path(dir, record.batches), text.as_bytes()).map_err(io_refusal)?;
    record.batches += 1;
    record.triples += count;
    record.staged_bytes += text.len() as u64;
    Ok(())
}

fn open_record(
    input: &ChunkInput<'_>,
    now_secs: u64,
    dir: &Path,
) -> Result<StageRecord, RdfStageRefusal> {
    let media_type = essence(input.media_type);
    if !LINE_ORIENTED.contains(&media_type.as_str()) {
        return Err(RdfStageRefusal::new(
            "RDF_MEDIA_TYPE_UNSUPPORTED",
            format!(
                "media type `{media_type}` cannot be staged in chunks; use application/n-triples or application/n-quads"
            ),
        ));
    }
    Ok(StageRecord {
        state: RdfStageState::Open,
        graph: input.graph.to_string(),
        media_type,
        chunks: 0,
        batches: 0,
        triples: 0,
        staged_bytes: 0,
        created_secs: now_secs,
    })
}

/// The refusal a chunk earns before it is parsed, if any.
fn chunk_refusal(
    record: &StageRecord,
    limits: RdfStageLimits,
    input: &ChunkInput<'_>,
) -> Option<RdfStageRefusal> {
    if input.seq != record.chunks {
        return Some(RdfStageRefusal::new(
            "RDF_STAGE_SEQUENCE_GAP",
            format!(
                "chunk {} arrived with {} chunks held",
                input.seq, record.chunks
            ),
        ));
    }
    if record.graph != input.graph || record.media_type != essence(input.media_type) {
        return Some(RdfStageRefusal::new(
            "RDF_STAGE_NOT_FOUND",
            "the chunk names another graph or media type than its stage opened with",
        ));
    }
    if input.body.len() as u64 > limits.chunk_max_bytes {
        return Some(RdfStageRefusal::new(
            "RDF_BODY_TOO_LARGE",
            format!(
                "a chunk may hold {} bytes (knob rdf_stage_chunk_max_bytes)",
                limits.chunk_max_bytes
            ),
        ));
    }
    None
}

/// Append one chunk (MEDULLA-FEDERATED-QUERY-R747.2). Chunk `0` opens the stage; any other
/// `seq` must equal the chunks held. The chunk is parsed here, and a refusal after the stage
/// exists aborts it.
pub fn append_chunk(
    root: &Path,
    principal: &str,
    now_secs: u64,
    limits: RdfStageLimits,
    input: ChunkInput<'_>,
) -> Result<StageHeld, RdfStageRefusal> {
    let _guard = lock();
    let dir = stage_dir(root, principal, input.stage_id);
    let mut record = match read_record(&dir)? {
        Some(record) => record,
        None if input.seq == 0 => open_record(&input, now_secs, &dir)?,
        None => {
            return Err(RdfStageRefusal::new(
                "RDF_STAGE_NOT_FOUND",
                format!(
                    "stage `{}` is not held; chunk 0 opens a stage",
                    input.stage_id
                ),
            ))
        }
    };
    record.state.apply(RdfStageEvent::Chunk).map_err(illegal)?;
    let outcome = stage_chunk(&dir, &mut record, limits, &input);
    if let Err(refusal) = outcome {
        abort_dir(&dir, record)?;
        return Err(refusal);
    }
    write_record(&dir, &record)?;
    Ok(StageHeld {
        chunks: record.chunks,
        bytes: record.staged_bytes,
    })
}

/// Parse and keep one chunk, then fold its bytes into the running digest.
fn stage_chunk(
    dir: &Path,
    record: &mut StageRecord,
    limits: RdfStageLimits,
    input: &ChunkInput<'_>,
) -> Result<(), RdfStageRefusal> {
    if let Some(refusal) = chunk_refusal(record, limits, input) {
        return Err(refusal);
    }
    if record.chunks > 0 && !digests().contains_key(dir) {
        return Err(RdfStageRefusal::new(
            "RDF_STAGE_NOT_FOUND",
            "the running digest of the stage is gone (the engine restarted); open a new stage",
        ));
    }
    let (complete, rest) = split_lines(read_carry(dir)?, input.body)?;
    let batch = if complete.trim().is_empty() {
        None
    } else {
        Some(parse_batch(&record.media_type, &record.graph, &complete)?)
    };
    keep_batch(dir, record, limits, batch)?;
    write_private(&carry_path(dir), &rest).map_err(io_refusal)?;
    record.chunks += 1;
    digests()
        .entry(dir.to_path_buf())
        .or_default()
        .update(input.body);
    Ok(())
}

/// Seal a stage and verify it (MEDULLA-FEDERATED-QUERY-R747.2): the chunk count, then the
/// SHA-256 of the chunk bytes, then the last line the stage still carries. A refusal aborts
/// the stage and leaves every graph unchanged.
pub fn seal_stage(
    root: &Path,
    principal: &str,
    limits: RdfStageLimits,
    stage_id: &str,
    expected: (&str, u32, &str),
) -> Result<SealedStage, RdfStageRefusal> {
    let (graph, chunk_count, sha256) = expected;
    let _guard = lock();
    let dir = stage_dir(root, principal, stage_id);
    let Some(opened) = read_record(&dir)? else {
        return Err(not_held(stage_id));
    };
    let mut record: StageRecord = opened;
    if record.graph != graph {
        return Err(RdfStageRefusal::new(
            "RDF_STAGE_NOT_FOUND",
            "the stage was opened for another graph",
        ));
    }
    if record.state != RdfStageState::Open {
        return Err(illegal(RdfStageTransitionRefused {
            state: record.state,
            event: RdfStageEvent::Commit,
        }));
    }
    record.state = record.state.apply(RdfStageEvent::Commit).map_err(illegal)?;
    match verify_sealed(&dir, &mut record, limits, (chunk_count, sha256)) {
        Ok(held) => {
            write_record(&dir, &record)?;
            let closing = Closing::take(dir.clone()).ok_or_else(|| {
                RdfStageRefusal::new(
                    "RDF_STAGE_STATE_ILLEGAL",
                    "another call is closing this stage",
                )
            })?;
            Ok(SealedStage {
                closing,
                graph: record.graph.clone(),
                batches: (0..record.batches)
                    .map(|index| batch_path(&dir, index))
                    .collect(),
                directory: bytes_dir(&dir),
                bytes: record.staged_bytes,
                triples: record.triples,
                sha256: held,
            })
        }
        Err(refusal) => {
            abort_dir(&dir, record)?;
            Err(refusal)
        }
    }
}

/// The checks of a seal, in order; the digest the chunks hashed to on success.
fn verify_sealed(
    dir: &Path,
    record: &mut StageRecord,
    limits: RdfStageLimits,
    expected: (u32, &str),
) -> Result<String, RdfStageRefusal> {
    let (chunk_count, sha256) = expected;
    if record.chunks != chunk_count {
        return Err(RdfStageRefusal::new(
            "RDF_STAGE_SEQUENCE_GAP",
            format!(
                "the commit names {chunk_count} chunks and the stage holds {}",
                record.chunks
            ),
        ));
    }
    let held =
        match digests().remove(dir) {
            Some(hasher) => hex::encode(hasher.finalize()),
            None if record.chunks == 0 => hex::encode(Sha256::digest(b"")),
            None => return Err(RdfStageRefusal::new(
                "RDF_STAGE_NOT_FOUND",
                "the running digest of the stage is gone (the engine restarted); open a new stage",
            )),
        };
    if !held.eq_ignore_ascii_case(sha256) {
        return Err(RdfStageRefusal::new(
            "RDF_STAGE_DIGEST_MISMATCH",
            "the SHA-256 of the chunks differs from the commit's",
        ));
    }
    let rest = read_carry(dir)?;
    if !rest.iter().all(u8::is_ascii_whitespace) {
        let text = String::from_utf8(rest).map_err(|_| {
            RdfStageRefusal::new("RDF_PARSE_FAILED", "the last line is not valid UTF-8")
        })?;
        let batch = parse_batch(&record.media_type, &record.graph, &text)?;
        keep_batch(dir, record, limits, Some(batch))?;
    }
    let _ = std::fs::remove_file(carry_path(dir));
    Ok(held)
}

/// Take over a stage that an earlier run of the engine sealed and did not close
/// (MEDULLA-FEDERATED-QUERY-R747.8). The caller finds out whether its graph was written and then
/// calls [`finish_stage`]; when it can not say, the stage stays as it was. `None` for any other
/// stage, one that a commit of this run is closing included.
pub fn take_interrupted(
    root: &Path,
    principal: &str,
    stage_id: &str,
    graph: &str,
) -> Result<Option<Closing>, RdfStageRefusal> {
    let _guard = lock();
    let dir = stage_dir(root, principal, stage_id);
    let interrupted = read_record(&dir)?
        .is_some_and(|record| record.state == RdfStageState::Sealed && record.graph == graph);
    Ok(interrupted.then(|| Closing::take(dir)).flatten())
}

/// Close a sealed stage after its commit: `Committed` when it landed, `Aborted` when it was
/// refused. The staged bytes are deleted either way.
pub fn finish_stage(
    root: &Path,
    principal: &str,
    stage_id: &str,
    committed: bool,
) -> Result<RdfStageState, RdfStageRefusal> {
    let _guard = lock();
    let dir = stage_dir(root, principal, stage_id);
    let Some(opened) = read_record(&dir)? else {
        return Err(not_held(stage_id));
    };
    let mut record: StageRecord = opened;
    let state = if committed {
        record.state = record.state.apply(RdfStageEvent::Commit).map_err(illegal)?;
        delete_bytes(&dir, &mut record);
        write_record(&dir, &record)?;
        record.state
    } else {
        abort_dir(&dir, record)?;
        RdfStageState::Aborted
    };
    Ok(state)
}

/// The triples of one staged batch.
pub(crate) fn read_batch(path: &Path) -> Result<Vec<medulla_rdf::oxrdf::Triple>, String> {
    let text = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
    medulla_rdf::mapping::parse_ntriples(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATES: [RdfStageState; 4] = [
        RdfStageState::Open,
        RdfStageState::Sealed,
        RdfStageState::Committed,
        RdfStageState::Aborted,
    ];
    const EVENTS: [RdfStageEvent; 4] = [
        RdfStageEvent::Chunk,
        RdfStageEvent::Commit,
        RdfStageEvent::Abort,
        RdfStageEvent::Expire,
    ];

    // spec: MEDULLA-FEDERATED-QUERY-R747.1
    #[test]
    fn every_legal_transition_applies_and_every_illegal_pair_is_refused() {
        use RdfStageEvent as E;
        use RdfStageState as S;
        let legal = [
            (S::Open, E::Chunk, S::Open),
            (S::Open, E::Commit, S::Sealed),
            (S::Sealed, E::Commit, S::Committed),
            (S::Open, E::Abort, S::Aborted),
            (S::Sealed, E::Abort, S::Aborted),
            (S::Open, E::Expire, S::Aborted),
        ];
        let mut applied = 0;
        for state in STATES {
            for event in EVENTS {
                let expected = legal
                    .iter()
                    .find(|(s, e, _)| *s == state && *e == event)
                    .map(|(_, _, next)| *next);
                match (state.apply(event), expected) {
                    (Ok(next), Some(want)) => {
                        assert_eq!(next, want, "{state:?} + {event:?}");
                        applied += 1;
                    }
                    (Err(refused), None) => {
                        let refusal: RdfStageTransitionRefused = refused;
                        assert_eq!((refusal.state, refusal.event), (state, event));
                        assert_eq!(illegal(refusal).code, "RDF_STAGE_STATE_ILLEGAL");
                    }
                    (got, want) => panic!("{state:?} + {event:?}: got {got:?}, want {want:?}"),
                }
            }
        }
        assert_eq!(applied, legal.len());
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rdf-stage-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("rdf-stage")
    }

    const LIMITS: RdfStageLimits = RdfStageLimits {
        chunk_max_bytes: 128,
        total_max_bytes: 400,
        ttl_secs: 3600,
    };

    const NT: &str = "application/n-triples";

    fn line(n: usize) -> Vec<u8> {
        format!("<http://ex/s{n}> <http://ex/p> <http://ex/o{n}> .\n").into_bytes()
    }

    fn put(root: &Path, who: &str, id: &str, seq: u32, body: &[u8]) -> Result<StageHeld, String> {
        append_chunk(
            root,
            who,
            100,
            LIMITS,
            ChunkInput {
                stage_id: id,
                seq,
                graph: "g",
                media_type: NT,
                body,
            },
        )
        .map_err(|r| r.code.to_string())
    }

    fn seal(
        root: &Path,
        who: &str,
        id: &str,
        count: u32,
        digest: &str,
    ) -> Result<SealedStage, RdfStageRefusal> {
        seal_stage(root, who, LIMITS, id, ("g", count, digest))
    }

    /// The persist directory of `root`.
    fn top(root: &Path) -> &Path {
        root.parent().unwrap()
    }

    fn files(root: &Path, prefix: &str) -> usize {
        walk(root)
            .into_iter()
            .filter(|p| {
                p.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with(prefix))
            })
            .count()
    }

    fn walk(dir: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                out.extend(walk(&path));
            } else {
                out.push(path);
            }
        }
        out
    }

    fn sha(bytes: &[u8]) -> String {
        hex::encode(Sha256::digest(bytes))
    }

    // spec: MEDULLA-FEDERATED-QUERY-R747.2
    #[test]
    fn a_gap_a_wrong_digest_and_an_oversized_chunk_each_refuse_and_abort() {
        let root = scratch("refuse");
        // A gap: chunk 2 after one chunk held; the refusal aborted the stage.
        put(&root, "p", "gap", 0, &line(1)).unwrap();
        assert_eq!(
            put(&root, "p", "gap", 2, &line(2)).unwrap_err(),
            "RDF_STAGE_SEQUENCE_GAP"
        );
        assert_eq!(
            put(&root, "p", "gap", 1, &line(2)).unwrap_err(),
            "RDF_STAGE_STATE_ILLEGAL"
        );
        // A wrong digest.
        put(&root, "p", "dig", 0, &line(1)).unwrap();
        put(&root, "p", "dig", 1, &line(2)).unwrap();
        let wrong = sha(b"not the chunks");
        assert_eq!(
            seal(&root, "p", "dig", 2, &wrong).unwrap_err().code,
            "RDF_STAGE_DIGEST_MISMATCH"
        );
        // A chunk count that differs from the chunks held.
        put(&root, "p", "cnt", 0, &line(1)).unwrap();
        let right = sha(&line(1));
        assert_eq!(
            seal(&root, "p", "cnt", 3, &right).unwrap_err().code,
            "RDF_STAGE_SEQUENCE_GAP"
        );
        // An oversized chunk names the limit and the knob; so does an oversized total.
        let refusal = append_chunk(
            &root,
            "p",
            100,
            LIMITS,
            ChunkInput {
                stage_id: "big",
                seq: 0,
                graph: "g",
                media_type: NT,
                body: &[b'x'; 129],
            },
        )
        .unwrap_err();
        assert_eq!(refusal.code, "RDF_BODY_TOO_LARGE");
        assert!(
            refusal.detail.contains("128") && refusal.detail.contains("rdf_stage_chunk_max_bytes")
        );
        let mut total = Err(String::new());
        for seq in 0..8 {
            total = put(
                &root,
                "p",
                "tot",
                seq,
                &[line(seq as usize), line(9)].concat(),
            );
            if total.is_err() {
                break;
            }
        }
        assert_eq!(total.unwrap_err(), "RDF_BODY_TOO_LARGE");
        // A parse error refuses at its chunk.
        put(&root, "p", "bad", 0, &line(1)).unwrap();
        assert_eq!(
            put(&root, "p", "bad", 1, b"this is not a triple\n").unwrap_err(),
            "RDF_PARSE_FAILED"
        );
        // Every refusal aborted its stage and deleted the bytes: nothing is held.
        assert_eq!(files(top(&root), "batch-"), 0);
        assert_eq!(files(top(&root), "carry"), 0);
        // A stage of another principal is not found.
        put(&root, "p", "mine", 0, &line(1)).unwrap();
        assert_eq!(
            put(&root, "q", "mine", 1, &line(2)).unwrap_err(),
            "RDF_STAGE_NOT_FOUND"
        );
        assert_eq!(
            seal(&root, "q", "mine", 1, &right).unwrap_err().code,
            "RDF_STAGE_NOT_FOUND"
        );
        // The good path: a line split across two chunks is carried, each complete line is
        // parsed when its chunk arrives, and the seal returns every batch.
        let whole = [line(1), line(2)].concat();
        let cut = line(1).len() + 5;
        put(&root, "p", "mine", 1, &whole[line(1).len()..cut]).unwrap();
        let held = put(&root, "p", "mine", 2, &whole[cut..]).unwrap();
        assert_eq!(held.chunks, 3);
        let digest = sha(&whole);
        let sealed = seal(&root, "p", "mine", 3, &digest).unwrap();
        assert_eq!(sealed.triples, 2);
        assert_eq!(sealed.sha256, digest);
        let read: usize = sealed
            .batches
            .iter()
            .map(|path| read_batch(path).unwrap().len())
            .sum();
        assert_eq!(read, 2);
        assert_eq!(
            finish_stage(&root, "p", "mine", true).unwrap(),
            RdfStageState::Committed
        );
        assert_eq!(files(top(&root), "batch-"), 0);
        // A first chunk of a type that does not split on lines refuses.
        let refused = append_chunk(
            &root,
            "p",
            100,
            LIMITS,
            ChunkInput {
                stage_id: "ttl",
                seq: 0,
                graph: "g",
                media_type: "text/turtle",
                body: b"",
            },
        )
        .unwrap_err();
        assert_eq!(refused.code, "RDF_MEDIA_TYPE_UNSUPPORTED");
        // An open stage older than its time to live expires and its bytes are deleted.
        put(&root, "p", "old", 0, &line(1)).unwrap();
        expire_stale(&root, 100 + 3600, 3600);
        assert!(walk(top(&root)).is_empty());
        let _ = std::fs::remove_dir_all(top(&root));
    }

    // spec: MEDULLA-FEDERATED-QUERY-R747.8
    #[test]
    fn a_stage_an_earlier_run_left_sealed_is_taken_over_once_and_closed() {
        let root = scratch("interrupted");
        let take = |id: &str| take_interrupted(&root, "p", id, "g").unwrap();
        for (id, written, ended) in [
            ("yes", true, RdfStageState::Committed),
            ("no", false, RdfStageState::Aborted),
        ] {
            put(&root, "p", id, 0, &line(1)).unwrap();
            assert!(take(id).is_none(), "an open stage is not interrupted");
            let sealed = seal(&root, "p", id, 1, &sha(&line(1))).unwrap();
            assert!(take(id).is_none(), "the commit of this run is under way");
            // The commit of an earlier run holds nothing in this one.
            drop(sealed);
            assert!(take_interrupted(&root, "p", id, "other").unwrap().is_none());
            let held = take(id).unwrap();
            assert!(take(id).is_none(), "one caller closes it");
            assert_eq!(finish_stage(&root, "p", id, written).unwrap(), ended);
            drop(held);
            assert!(take(id).is_none());
            assert_eq!(files(top(&root), "batch-"), 0);
        }
        let _ = std::fs::remove_dir_all(top(&root));
    }
}
