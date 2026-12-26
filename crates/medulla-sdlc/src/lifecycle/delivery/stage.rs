//! Assignment reports and the derived delivery stage (MEDULLA-SDLC-R019.7).
//!
//! [`record_report`] applies one agent report to a delivery and returns the new
//! record; it writes nothing. [`derive_stage`] is a pure read that computes the stage
//! on each call. The stage is never stored.

use std::collections::BTreeSet;

use medulla_source_types::delivery::{
    AssignmentEvent, AssignmentReport, AssignmentState, Delivery, DeliveryAssignment,
    DeliveryInput, DeliveryProposal, DeliveryQuestion, DeliveryReportRefusal, DeliveryReportState,
    DeliveryReportWrite, DeliveryStage, FeedbackKind, InputSource, ProposalState, ANSWER_INVALID,
    ANSWER_MAX_CHARS, DELIVERY_NO_QUESTION, QUESTION_MAX_CHARS,
};

/// Apply one report to `delivery`. `known_verdicts` is the set of gate verdict IDs of the
/// delivery's proposals.
pub fn record_report(
    delivery: &Delivery,
    write: &DeliveryReportWrite,
    known_verdicts: &BTreeSet<String>,
) -> Result<Delivery, DeliveryReportRefusal> {
    let index = delivery
        .assignments
        .iter()
        .position(|a| a.id == write.assignment_id)
        .ok_or_else(|| DeliveryReportRefusal::AssignmentUnknown(write.assignment_id.clone()))?;
    if delivery.assignments[index].state == AssignmentState::Ended {
        return Err(DeliveryReportRefusal::AssignmentEnded(
            write.assignment_id.clone(),
        ));
    }
    if write.state == DeliveryReportState::Ready {
        if write.evidence.is_empty() {
            return Err(DeliveryReportRefusal::EvidenceMissing(
                "a ready report needs evidence".to_owned(),
            ));
        }
        if let Some(unknown) = write
            .evidence
            .iter()
            .find(|id| !known_verdicts.contains(*id))
        {
            return Err(DeliveryReportRefusal::EvidenceMissing(format!(
                "unknown verdict {unknown}"
            )));
        }
    }

    if let Some(text) = &write.question {
        let length = text.chars().count();
        if length > QUESTION_MAX_CHARS {
            return Err(DeliveryReportRefusal::QuestionTooLong(length));
        }
    }

    let mut next = delivery.clone();
    let seq = next.next_seq();
    let assignment: &mut DeliveryAssignment = &mut next.assignments[index];
    if let Ok(running) = assignment.state.apply(AssignmentEvent::Start) {
        assignment.state = running;
    }
    assignment.report = Some(AssignmentReport {
        state: write.state,
        summary: write.summary.clone(),
        proposal: write.proposal.clone(),
        evidence: write.evidence.clone(),
        seq,
    });
    if let Some(id) = &write.proposal {
        if !next.proposals.iter().any(|p| &p.id == id) {
            next.proposals.push(DeliveryProposal {
                id: id.clone(),
                state: ProposalState::Open,
            });
        }
    }
    set_attention(&mut next, write, seq);
    Ok(next)
}

/// Update the one open question of `delivery` from a report (MEDULLA-SDLC-R019.8).
///
/// A `ready` report or an explicit empty question clears it. A question text that equals
/// the open one keeps it as it is. Another text replaces it and takes `seq`. The question
/// names, in `raised_by`, the event of the latest person input, when there is one. A report
/// without a question leaves the open one in place. The caller has checked the length.
pub fn set_attention(delivery: &mut Delivery, write: &DeliveryReportWrite, seq: u64) {
    if write.state == DeliveryReportState::Ready {
        delivery.attention = None;
        return;
    }
    let Some(text) = &write.question else {
        return;
    };
    if text.is_empty() {
        delivery.attention = None;
        return;
    }
    if delivery.attention.as_ref().is_some_and(|q| &q.text == text) {
        return;
    }
    let raised_by = delivery
        .inputs
        .iter()
        .filter(|i| i.source == InputSource::Person)
        .max_by_key(|i| i.seq)
        .map(|i| i.event_id.clone());
    delivery.attention = Some(DeliveryQuestion {
        text: text.clone(),
        raised_by,
        seq,
    });
}

/// Record a person's answer to the open question of `delivery` (MEDULLA-SDLC-R019.17).
///
/// The answer becomes one person input of the delivery (`conversation_comment`, the answer text
/// in `detail`, the event id derived from the delivery id and the new sequence number) and the
/// open question is cleared, so the derived stage leaves `person_answer`. A delivery with no
/// open question refuses `DELIVERY_NO_QUESTION`; a blank answer, or one over
/// [`ANSWER_MAX_CHARS`], refuses `ANSWER_INVALID`. Pure: the caller writes the returned record.
pub fn record_answer(delivery: &Delivery, answer: &str) -> Result<Delivery, String> {
    let length = answer.chars().count();
    if answer.trim().is_empty() || length > ANSWER_MAX_CHARS {
        return Err(format!(
            "{ANSWER_INVALID}: an answer has 1 to {ANSWER_MAX_CHARS} characters"
        ));
    }
    if delivery.attention.is_none() || delivery.ended.is_some() {
        return Err(format!(
            "{DELIVERY_NO_QUESTION}: the delivery has no open question"
        ));
    }
    let mut next = delivery.clone();
    let seq = next.next_seq();
    next.inputs.push(DeliveryInput {
        event_id: format!("answer:{}:{seq}", delivery.id),
        kind: FeedbackKind::ConversationComment,
        source: InputSource::Person,
        seq,
        detail: Some(answer.to_string()),
    });
    next.attention = None;
    Ok(next)
}

/// The report with the highest `seq` over every assignment of the delivery.
fn latest_report(delivery: &Delivery) -> Option<&AssignmentReport> {
    delivery
        .assignments
        .iter()
        .filter_map(|a| a.report.as_ref())
        .max_by_key(|r| r.seq)
}

/// Derive the stage of a delivery. The first matching rule wins.
pub fn derive_stage(delivery: &Delivery) -> DeliveryStage {
    if delivery.ended.is_some() {
        return DeliveryStage::Ended;
    }
    if delivery.attention.is_some() {
        return DeliveryStage::PersonAnswer;
    }
    let latest = latest_report(delivery);
    if let Some(report) = latest {
        if report.state == DeliveryReportState::Ready
            && delivery
                .proposals
                .iter()
                .any(|p| p.state == ProposalState::Open)
        {
            return DeliveryStage::PersonReview;
        }
        if matches!(
            report.state,
            DeliveryReportState::Blocked | DeliveryReportState::Failed
        ) && !delivery
            .inputs
            .iter()
            .any(|i| i.source == InputSource::Person && i.seq > report.seq)
        {
            return if report.state == DeliveryReportState::Blocked {
                DeliveryStage::PersonBlocked
            } else {
                DeliveryStage::PersonFailed
            };
        }
    }
    if !delivery
        .assignments
        .iter()
        .any(|a| a.state == AssignmentState::Running)
    {
        return DeliveryStage::WorkingQueued;
    }
    if latest.is_some_and(|r| r.state == DeliveryReportState::Waiting) {
        return DeliveryStage::Idle;
    }
    DeliveryStage::Working
}
