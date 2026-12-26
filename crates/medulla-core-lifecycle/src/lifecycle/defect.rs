//! Defect intake (MEDULLA-SDLC-R003.2): symptom normalization, the signature digest
//! and deduplication. An open defect with the same signature absorbs a new
//! symptom; a closed one reopens.

use medulla_method_contract::transition_refused::TransitionRefused;
use medulla_source_types::defect_machine::{DefectEvent, DefectFacts};
use medulla_source_types::{
    lifecycle::defect_id, lifecycle::sha256_hex, lifecycle::Defect, lifecycle::DefectIntake,
    lifecycle::DefectStatus, lifecycle::Severity, lifecycle::Symptom,
};

fn is_hex_address(token: &str) -> bool {
    token
        .strip_prefix("0x")
        .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_hexdigit()))
}

fn is_temp_path(token: &str) -> bool {
    token.contains('/')
        && token
            .split('/')
            .any(|part| matches!(part, "tmp" | "folders"))
}

/// Drop trailing `:line` and `:line:col` suffixes from a path-like token.
fn strip_line_suffix(token: &str) -> &str {
    let mut end = token.len();
    for _ in 0..2 {
        match token[..end].rsplit_once(':') {
            Some((head, tail)) if !tail.is_empty() && tail.chars().all(|c| c.is_ascii_digit()) => {
                end = head.len();
            }
            _ => break,
        }
    }
    &token[..end]
}

fn is_line_number(token: &str) -> bool {
    let digits = token.trim_end_matches([',', ':', ';', ')']);
    !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())
}

/// Normalize a symptom: strip addresses, line numbers and temporary paths, and
/// collapse whitespace.
pub fn normalize_symptom(text: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut tokens = text.split_whitespace().peekable();
    while let Some(token) = tokens.next() {
        let bare = token.trim_matches(|c| matches!(c, '(' | ')' | ',' | ';' | '"' | '\''));
        if bare.eq_ignore_ascii_case("line") && tokens.peek().is_some_and(|n| is_line_number(n)) {
            tokens.next();
            continue;
        }
        out.push(if is_hex_address(bare) {
            "<addr>".to_owned()
        } else if is_temp_path(bare) {
            "<tmp>".to_owned()
        } else {
            strip_line_suffix(token).to_owned()
        });
    }
    out.join(" ")
}

/// The signature digest of a symptom: SHA-256 of its normalized text.
pub fn signature_digest(text: &str) -> String {
    sha256_hex(normalize_symptom(text).as_bytes())
}

/// What `FileDefect` did with a symptom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileOutcome {
    Created(String),
    Absorbed(String),
    Reopened(String),
}

/// The defects of one repository, deduplicated by signature.
#[derive(Clone, Debug, Default)]
pub struct DefectBook {
    defects: Vec<Defect>,
}

fn is_open(status: DefectStatus) -> bool {
    !matches!(status, DefectStatus::Closed | DefectStatus::Rejected)
}

impl DefectBook {
    /// A book over the defects already stored for one repository.
    pub fn from_defects(defects: Vec<Defect>) -> Self {
        Self { defects }
    }

    pub fn defects(&self) -> &[Defect] {
        &self.defects
    }

    /// Fire a defect machine event (MEDULLA-SDLC-R030.1). Returns the new status, `None`
    /// for an unknown id, or the typed refusal of an illegal transition.
    pub fn fire(
        &mut self,
        id: &str,
        event: DefectEvent,
        facts: DefectFacts,
    ) -> Result<Option<DefectStatus>, TransitionRefused> {
        let Some(defect) = self.defects.iter_mut().find(|d| d.id == id) else {
            return Ok(None);
        };
        defect.status = defect.status.apply(event, facts)?;
        Ok(Some(defect.status))
    }

    fn find(&self, repo: &str, signature: &str) -> Option<usize> {
        let matching = |d: &&Defect| d.repo == repo && d.signature_digest == signature;
        let by_state = |open: bool| {
            self.defects.iter().position(|d| {
                matching(&d) && is_open(d.status) == open && d.status != DefectStatus::Rejected
            })
        };
        by_state(true).or_else(|| by_state(false))
    }

    /// The first free id from the count of the defects on: a book may miss a number that is
    /// stored and can not be read.
    fn free_id(&self) -> String {
        let mut number = self.defects.len() + 1;
        loop {
            let id = defect_id(number);
            if !self.defects.iter().any(|defect| defect.id == id) {
                return id;
            }
            number += 1;
        }
    }

    /// File a symptom. Equal normalized symptoms land on one defect.
    pub fn file(
        &mut self,
        repo: &str,
        intake: DefectIntake,
        title: &str,
        severity_hint: Option<Severity>,
        symptom: Symptom,
    ) -> FileOutcome {
        let signature = signature_digest(&symptom.text);
        let Some(index) = self.find(repo, &signature) else {
            let id = self.free_id();
            self.defects.push(Defect {
                id: id.clone(),
                repo: repo.to_owned(),
                title: title.to_owned(),
                intake,
                signature_digest: signature,
                severity: severity_hint.unwrap_or(Severity::Medium),
                status: DefectStatus::New,
                created_at: symptom.observed_at,
                symptoms: vec![symptom],
            });
            return FileOutcome::Created(id);
        };
        let defect = &mut self.defects[index];
        let reopened = !is_open(defect.status);
        if reopened {
            // The re-observed symptom is the recorded reason of D08/D09.
            let reason = DefectFacts {
                reason_recorded: true,
                ..DefectFacts::default()
            };
            defect.status = defect
                .status
                .apply(DefectEvent::Reopen, reason)
                .expect("closed and rejected defects reopen");
        }
        defect.symptoms.push(symptom);
        if reopened {
            FileOutcome::Reopened(defect.id.clone())
        } else {
            FileOutcome::Absorbed(defect.id.clone())
        }
    }
}
