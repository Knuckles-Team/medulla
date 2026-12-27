use super::*;
use serde_json::json;

fn row(tenant: &str, kind: &str, status: &str) -> Map<String, Value> {
    json!({
        "node_type": "WorkItem",
        "tenant": tenant,
        "kind": kind,
        "status": status,
        "payload_ref": "au-task:sha256:abc",
        "metadata": {"au:description": "summarize"},
        "row_revision": 3,
        "updated_at": 12.3456,
        "lease_owner": "worker-a",
        "lease_epoch": 4,
        "fencing_token": 9,
    })
    .as_object()
    .cloned()
    .expect("fixture row is an object")
}

/// A reader of `tenant-a`, with or without a right on all its items.
fn reader(all_items: bool) -> WorkItemReader {
    WorkItemReader {
        submitter: WorkItemSubmitter {
            principal: "principal:ann".into(),
            tenant: "tenant-a".into(),
        },
        all_items,
    }
}

fn list(limit: u32, cursor: Option<String>, kind: Option<&str>) -> WorkItemListRequest {
    WorkItemListRequest {
        tenant: "tenant-a".to_string(),
        cursor,
        limit,
        kind: kind.map(str::to_string),
        metadata_match: None,
        submitter: None,
        states: Vec::new(),
        lease_ended_before_ms: None,
        conversation_id: None,
        extras: Default::default(),
        reader: reader(true),
    }
}

/// Drive one page the way the store does: skip the cursor row, offer each row, close.
fn page(rows: &[(String, Map<String, Value>)], request: &WorkItemListRequest) -> WorkItemPage {
    let resume_after = request.resume_after().expect("cursor decodes");
    let mut scan = medulla_types::keyset_page::KeysetScan::new(request);
    for (id, props) in rows {
        if resume_after.as_deref() >= Some(id.as_str()) {
            continue;
        }
        if !scan.offer((id, id), 100, props).expect("row projects") {
            break;
        }
    }
    scan.finish().into()
}

fn mixed_rows() -> Vec<(String, Map<String, Value>)> {
    let mut rows = Vec::new();
    for index in 0..7 {
        let tenant = if index % 2 == 0 {
            "tenant-a"
        } else {
            "tenant-b"
        };
        rows.push((format!("wi-{index}"), row(tenant, "au.task", "ready")));
    }
    rows.push(("wi-7".to_string(), row("tenant-a", "other", "running")));
    rows
}

#[test]
fn the_view_carries_no_lease_authority_and_projects_revision_and_time() {
    let view =
        WorkItemView::from_tenant_row("wi-1", &row("tenant-a", "au.task", "leased"), "tenant-a")
            .unwrap()
            .expect("own tenant's WorkItem is visible");
    assert_eq!(view.status, WorkItemStatus::Leased);
    assert_eq!(view.version, 3);
    assert_eq!(view.updated_at_ms, 12_346);
    assert_eq!(view.input_ref, "au-task:sha256:abc");
    let wire = serde_json::to_value(&view).unwrap();
    let mut keys: Vec<&str> = wire
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "effect_phase",
            "effect_receipt",
            "input_ref",
            "kind",
            "metadata",
            "status",
            "updated_at_ms",
            "version",
            "work_item_id"
        ]
    );
}

#[test]
fn another_tenants_row_and_a_non_work_item_are_invisible() {
    let foreign = row("tenant-b", "au.task", "ready");
    assert_eq!(
        WorkItemView::from_tenant_row("wi-1", &foreign, "tenant-a").unwrap(),
        None
    );
    let mut plain = row("tenant-a", "au.task", "ready");
    plain.insert("node_type".into(), json!("Document"));
    assert_eq!(
        WorkItemView::from_tenant_row("n-1", &plain, "tenant-a").unwrap(),
        None
    );
    let legacy = row("tenant-a", "au.task", "completed");
    assert!(WorkItemView::from_tenant_row("wi-1", &legacy, "tenant-a").is_err());
}

#[test]
fn a_row_without_a_revision_reads_as_revision_one() {
    let mut unrevised = row("tenant-a", "au.task", "ready");
    unrevised.remove(WORK_ITEM_ROW_REVISION);
    let view = WorkItemView::from_tenant_row("wi-1", &unrevised, "tenant-a")
        .unwrap()
        .unwrap();
    assert_eq!(view.version, 1);
}

#[test]
fn paging_walks_every_own_row_exactly_once_and_ends_without_a_cursor() {
    let rows = mixed_rows();
    let mut seen = Vec::new();
    let mut cursor = None;
    for _ in 0..rows.len() {
        let current = page(&rows, &list(2, cursor.take(), None));
        seen.extend(current.items.into_iter().map(|item| item.work_item_id));
        cursor = current.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(cursor, None);
    assert_eq!(seen, ["wi-0", "wi-2", "wi-4", "wi-6", "wi-7"]);
}

#[test]
fn a_kind_filter_selects_within_the_same_scan() {
    let only_other = page(&mixed_rows(), &list(100, None, Some("other")));
    let ids: Vec<&str> = only_other
        .items
        .iter()
        .map(|item| item.work_item_id.as_str())
        .collect();
    assert_eq!(ids, ["wi-7"]);
    assert_eq!(only_other.next_cursor, None);
}

#[test]
fn a_cursor_is_bound_to_the_tenant_it_was_minted_for() {
    let first = page(&mixed_rows(), &list(1, None, None));
    let cursor = first.next_cursor.expect("a limited page resumes");
    let mut foreign = list(1, Some(cursor), None);
    foreign.tenant = "tenant-b".to_string();
    let error = foreign.resume_after().unwrap_err();
    assert_eq!(error, "WorkItem list cursor was not minted for this tenant");
}

// spec: MEDULLA-DURABLE-KERNEL-R028.10
#[test]
fn a_page_is_full_or_the_last_and_says_whether_more_follow() {
    let mut rows: Vec<(String, Map<String, Value>)> = (0..5_000)
        .map(|index| (format!("n-{index:05}"), row("tenant-b", "au.task", "ready")))
        .collect();
    rows.push(("wi-1".into(), row("tenant-a", "au.task", "ready")));
    rows.push(("wi-2".into(), row("tenant-a", "au.task", "ready")));
    let first = page(&rows, &list(1, None, None));
    assert_eq!(first.items[0].work_item_id, "wi-1");
    let second = page(&rows, &list(1, first.next_cursor, None));
    assert_eq!(second.items[0].work_item_id, "wi-2");
    assert_eq!(second.next_cursor, None, "a full page that is the last one");
}

// spec: MEDULLA-DURABLE-KERNEL-R028.10
/// An item that records no submitter is not shown to a person: the page gives no sign of it.
#[test]
fn an_item_the_reader_may_not_see_is_not_hinted_at() {
    let mut own = row("tenant-a", "au.task", "ready");
    own.insert(
        WORK_ITEM_SUBMITTER.into(),
        json!({"principal": "principal:ann", "tenant": "tenant-a"}),
    );
    let mut request = list(1, None, None);
    request.reader = reader(false);
    let rows = [
        ("wi-1".to_string(), own),
        ("wi-2".to_string(), row("tenant-a", "au.task", "ready")),
    ];
    let seen = page(&rows, &request);
    assert_eq!((seen.items.len(), seen.next_cursor), (1, None));
}

// spec: MEDULLA-DURABLE-KERNEL-R028.10
/// A person who filters by content asks only for the own items, whoever the filter names.
#[test]
fn a_filter_on_content_asks_for_the_own_items() {
    let mut request = list(1, None, None);
    request.reader = reader(false);
    assert_eq!(request.scope().owner, None);
    request.submitter = Some("principal:bob".into());
    assert_eq!(request.scope().owner, Some("principal:ann"));
    request.reader = reader(true);
    assert_eq!(request.scope().owner, Some("principal:bob"));
}

#[test]
fn request_bounds_are_enforced() {
    assert!(list(0, None, None).validate().is_err());
    assert!(list(MAX_WORK_ITEM_LIST_LIMIT + 1, None, None)
        .validate()
        .is_err());
    assert!(list(MAX_WORK_ITEM_LIST_LIMIT, None, Some(" "))
        .validate()
        .is_err());
    list(MAX_WORK_ITEM_LIST_LIMIT, None, Some("au.task"))
        .validate()
        .unwrap();
    assert!(validate_work_item_get("tenant-a", "").is_err());
    assert!(validate_work_item_get("", "wi-1").is_err());
    validate_work_item_get("tenant-a", "wi-1").unwrap();
}

#[test]
fn a_metadata_match_selects_exact_top_level_pairs_and_is_bounded() {
    let mut rows = mixed_rows();
    rows[2]
        .1
        .insert("metadata".into(), json!({"correlation_id": "c-9", "x": 1}));
    let mut request = list(100, None, None);
    request.metadata_match = json!({"correlation_id": "c-9"}).as_object().cloned();
    request.validate().unwrap();
    let ids: Vec<String> = page(&rows, &request)
        .items
        .into_iter()
        .map(|item| item.work_item_id)
        .collect();
    assert_eq!(ids, ["wi-2"]);

    request.metadata_match = Some(Map::new());
    assert!(request.validate().is_err());
    let too_many: Map<String, Value> = (0..=medulla_types::keyset_page::MAX_PAIR_FILTER_KEYS)
        .map(|index| (format!("k{index}"), json!(index)))
        .collect();
    request.metadata_match = Some(too_many);
    assert!(request.validate().is_err());
}

#[test]
fn effect_records_round_trip_with_golden_digest() {
    let mut stored = row("tenant-a", "agent_turn", "running");
    stored.insert("effect_phase".into(), json!("started"));
    let view = WorkItemView::from_tenant_row("wi-1", &stored, "tenant-a")
        .expect("projects")
        .expect("visible");
    assert_eq!(view.effect_phase, EffectPhase::Started);
    let back: WorkItemView =
        serde_json::from_value(serde_json::to_value(&view).expect("ser")).expect("de");
    assert_eq!(back, view);
    assert!(NATIVE_WORK_ITEM_ROW_KEYS.contains(&WORK_ITEM_EFFECT_PHASE));
    for phase in [
        EffectPhase::Unstarted,
        EffectPhase::Started,
        EffectPhase::Resolved,
    ] {
        let mut r = Map::new();
        r.insert(WORK_ITEM_EFFECT_PHASE.into(), json!(phase.as_stored()));
        assert_eq!(EffectPhase::from_row(&r), Ok(phase));
    }
    assert_eq!(
        EffectPhase::from_row(&Map::new()),
        Ok(EffectPhase::Unstarted)
    );

    let canonical = br#"{"op":"charge","amount":5}"#;
    let request_ref = AdmittedRequest::request_ref_of(canonical);
    assert_eq!(
        request_ref,
        "sha256:1b52805c1a1c1c410c4e7843cc048a189d1cc1aa34138f5bf95ebbcf0b704634"
    );
    let request = AdmittedRequest {
        request_ref: request_ref.clone(),
        tenant: "tenant-a".into(),
        session_ref: "session-1".into(),
        payload_digest: request_ref.clone(),
        bytes: canonical.to_vec(),
    };
    let receipt = EffectReceipt {
        job_id: "wi-1".into(),
        request_ref,
        principal_ref: "principal-a".into(),
        outcome: EffectOutcome::NotApplied,
        receipt_ref: ReceiptId::parse(&format!("sha256:{}", "d".repeat(64))).unwrap(),
        committed_at: 1_700_000_000_000,
    };
    let receipt_json = serde_json::to_value(&receipt).expect("ser");
    assert_eq!(receipt_json["outcome"], json!("not_applied"));
    assert_eq!(
        serde_json::from_value::<EffectReceipt>(receipt_json).expect("de"),
        receipt
    );
    let request_back: AdmittedRequest =
        serde_json::from_value(serde_json::to_value(&request).expect("ser")).expect("de");
    assert_eq!(request_back, request);
}

// spec: MEDULLA-DURABLE-KERNEL-R820.4
#[test]
fn admitted_request_refusals_are_registered_codes() {
    let bytes = b"{\"call\":\"send\"}".to_vec();
    let request = AdmittedRequest {
        request_ref: AdmittedRequest::request_ref_of(&bytes),
        tenant: "t".into(),
        session_ref: "s".into(),
        payload_digest: "blob:p".into(),
        bytes: bytes.clone(),
    };
    let record = request.admit().expect("admits");
    assert_eq!(record.request_ref, request.request_ref);
    assert_eq!(record.payload_ref, "blob:p");

    let tampered = AdmittedRequest {
        bytes: b"{\"call\":\"drop\"}".to_vec(),
        ..request.clone()
    };
    let error = tampered.admit().unwrap_err();
    assert!(
        error.starts_with("ADMITTED_REQUEST_DIGEST_MISMATCH:"),
        "{error}"
    );

    let big = vec![0u8; MAX_ADMITTED_REQUEST_BYTES + 1];
    let oversized = AdmittedRequest {
        request_ref: AdmittedRequest::request_ref_of(&big),
        bytes: big,
        ..request
    };
    let error = oversized.admit().unwrap_err();
    assert!(error.starts_with("ADMITTED_REQUEST_TOO_LARGE:"), "{error}");
}

// spec: MEDULLA-DURABLE-KERNEL-R875.3
#[test]
fn terminal_event_read_tag_is_not_a_lifecycle_field() {
    let unavailable = serde_json::to_value(TerminalEventRead::default()).unwrap();
    assert_eq!(
        unavailable,
        json!({"availability": "unavailable", "reason": "legacy_unbound"})
    );
    assert!(unavailable.get("status").is_none());
    assert_eq!(
        serde_json::from_value::<TerminalEventRead>(unavailable).unwrap(),
        TerminalEventRead::default()
    );
    // Hard cutover: the old tag key is refused, not aliased.
    assert!(serde_json::from_value::<TerminalEventRead>(
        json!({"status": "unavailable", "reason": "legacy_unbound"})
    )
    .is_err());
}

// spec: MEDULLA-DURABLE-KERNEL-R820.1
#[test]
fn receipt_id_is_sha256_with_lowercase_hex() {
    let valid = format!("sha256:{}", "ab".repeat(32));
    assert_eq!(ReceiptId::parse(&valid).unwrap().as_str(), valid);
    for invalid in [
        "receipt-1",
        "sha256:abc",
        &format!("sha256:{}", "AB".repeat(32)),
        &format!("md5:{}", "ab".repeat(32)),
    ] {
        assert!(ReceiptId::parse(invalid).is_err(), "{invalid}");
    }
    let wire = serde_json::to_string(&ReceiptId::parse(&valid).unwrap()).unwrap();
    assert_eq!(wire, format!("\"{valid}\""));
    // A receipt of an earlier release is read with the id it was stored with.
    let recorded: ReceiptId = serde_json::from_str("\"receipt-1\"").unwrap();
    assert_eq!(recorded.as_str(), "receipt-1");
    assert!(!recorded.is_digest());
}

/// The item of `row`, submitted by `principal`; `None` leaves it without a submitter.
fn submitted(principal: Option<&str>) -> Map<String, Value> {
    let mut row = row("tenant-a", "au.task", "leased");
    row.insert("lease_expires_at".into(), json!(20.5));
    if let Some(principal) = principal {
        let submitter = json!({"principal": principal, "tenant": "tenant-a"});
        row.insert(WORK_ITEM_SUBMITTER.into(), submitter);
    }
    row
}

// spec: MEDULLA-IDENTITY-R763.4, MEDULLA-IDENTITY-R763.6
#[test]
fn a_reader_sees_its_own_item_the_outline_of_another_and_no_unowned_one() {
    let view = |principal| {
        WorkItemView::from_tenant_row("wi-1", &submitted(principal), "tenant-a")
            .unwrap()
            .expect("a row of the tenant")
    };
    for principal in [Some("principal:ann"), Some("principal:ben"), None] {
        let whole = view(principal);
        assert_eq!(whole.lease_expires_at_ms, Some(20_500));
        assert_eq!(reader(true).sight(whole.clone()), Some(whole));
    }

    let own = reader(false).sight(view(Some("principal:ann"))).unwrap();
    assert_eq!(own.input_ref, "au-task:sha256:abc");
    assert_eq!(own.lease_expires_at_ms, None);

    let other = reader(false).sight(view(Some("principal:ben"))).unwrap();
    let shown = serde_json::to_value(&other).unwrap();
    assert_eq!(
        shown,
        json!({
            "work_item_id": "wi-1", "kind": "au.task", "status": "leased", "version": 3,
            "updated_at_ms": other.updated_at_ms, "input_ref": "", "metadata": {},
            "effect_phase": "unstarted", "effect_receipt": null,
        })
    );
    assert_eq!(reader(false).sight(view(None)), None);
}

// spec: MEDULLA-IDENTITY-R763.4
#[test]
fn a_filter_on_a_hidden_field_finds_nothing_of_another_person() {
    let rows = vec![
        ("wi-1".to_string(), submitted(Some("principal:ann"))),
        ("wi-2".to_string(), submitted(Some("principal:ben"))),
        ("wi-3".to_string(), submitted(None)),
    ];
    let wanted = json!({"au:description": "summarize"});
    for (all_items, by_metadata, by_kind) in [
        (
            true,
            vec!["wi-1", "wi-2", "wi-3"],
            vec!["wi-1", "wi-2", "wi-3"],
        ),
        (false, vec!["wi-1"], vec!["wi-1", "wi-2"]),
    ] {
        let mut request = list(10, None, Some("au.task"));
        request.reader = reader(all_items);
        let ids = |request: &WorkItemListRequest| {
            let found = page(&rows, request);
            assert_eq!(found.next_cursor, None);
            let ids = found.items.into_iter().map(|item| item.work_item_id);
            ids.collect::<Vec<_>>()
        };
        assert_eq!(ids(&request), by_kind);
        request.metadata_match = wanted.as_object().cloned();
        assert_eq!(ids(&request), by_metadata);
        request.metadata_match = None;
        request.submitter = Some("principal:ben".into());
        let named = if all_items { vec!["wi-2"] } else { vec![] };
        assert_eq!(ids(&request), named);
    }
}
