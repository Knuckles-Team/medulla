//! The decoder of a replicated modality receipt takes one receipt or a bounded stream of them.

use medulla_protocol_types_result_contract::support_04::ResultPayload;
use serde::Serialize;

fn encode_modality_replay_wire<T: Serialize + ?Sized>(value: &T) -> Vec<u8> {
    let inner = rmp_serde::to_vec_named(value).unwrap();
    rmp_serde::to_vec_named(&ResultPayload::Raw(inner)).unwrap()
}

fn single_wire() -> Vec<u8> {
    let outcome = medulla_modality::ApplyOutcome {
        disposition: medulla_modality::ApplyDisposition::Applied,
        observation_version: 11,
        event_sequence: 17,
    };
    encode_modality_replay_wire(&outcome)
}

fn stream_wire() -> Vec<u8> {
    let outcomes = vec![
        medulla_modality::ApplyOutcome {
            disposition: medulla_modality::ApplyDisposition::Applied,
            observation_version: 11,
            event_sequence: 17,
        },
        medulla_modality::ApplyOutcome {
            disposition: medulla_modality::ApplyDisposition::IdempotentReplay,
            observation_version: 12,
            event_sequence: 18,
        },
    ];
    encode_modality_replay_wire(&outcomes)
}

#[test]
fn replay_decoder_accepts_single_receipt() {
    let payload = medulla_raft_command::modality::decode_sanitized_modality_result(
        medulla_types_contract::modality::ServedModalityKind::Document,
        medulla_raft_command::modality::SanitizedModalityMutation::Ingest,
        &single_wire(),
    )
    .unwrap();
    let ResultPayload::Raw(bytes) = payload else {
        panic!("typed replay receipt must remain a compact byte payload");
    };
    let outcome: medulla_modality::ApplyOutcome = rmp_serde::from_slice(&bytes).unwrap();
    assert_eq!(outcome.observation_version, 11);
    assert_eq!(outcome.event_sequence, 17);
}

#[test]
fn replay_decoder_accepts_bounded_stream_receipt() {
    let payload = medulla_raft_command::modality::decode_sanitized_modality_result(
        medulla_types_contract::modality::ServedModalityKind::Document,
        medulla_raft_command::modality::SanitizedModalityMutation::IngestStream,
        &stream_wire(),
    )
    .unwrap();
    let ResultPayload::Raw(bytes) = payload else {
        panic!("typed replay receipt must remain a compact byte payload");
    };
    let outcomes: Vec<medulla_modality::ApplyOutcome> = rmp_serde::from_slice(&bytes).unwrap();
    assert_eq!(outcomes.len(), 2);
    assert_eq!(
        outcomes[1].disposition,
        medulla_modality::ApplyDisposition::IdempotentReplay
    );
}

#[test]
fn replay_decoder_rejects_wrong_shape_and_oversized_receipts() {
    let wrong_payload = rmp_serde::to_vec_named(&ResultPayload::Bool(true)).unwrap();
    assert!(
        medulla_raft_command::modality::decode_sanitized_modality_result(
            medulla_types_contract::modality::ServedModalityKind::Document,
            medulla_raft_command::modality::SanitizedModalityMutation::Ingest,
            &wrong_payload,
        )
        .is_err()
    );

    // A stream operation requires the typed stream result; a single outcome
    // must not be silently reinterpreted as a one-item stream.
    assert!(
        medulla_raft_command::modality::decode_sanitized_modality_result(
            medulla_types_contract::modality::ServedModalityKind::Document,
            medulla_raft_command::modality::SanitizedModalityMutation::IngestStream,
            &single_wire(),
        )
        .is_err()
    );

    let outcome = medulla_modality::ApplyOutcome {
        disposition: medulla_modality::ApplyDisposition::Applied,
        observation_version: 1,
        event_sequence: 1,
    };
    let oversized = vec![outcome; 65];
    let oversized_wire = encode_modality_replay_wire(&oversized);
    assert!(
        medulla_raft_command::modality::decode_sanitized_modality_result(
            medulla_types_contract::modality::ServedModalityKind::Document,
            medulla_raft_command::modality::SanitizedModalityMutation::IngestStream,
            &oversized_wire,
        )
        .is_err()
    );
}
