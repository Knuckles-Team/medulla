//! The embedding-binding catalog against the schema a real table store persisted
//! (moved from `medulla_table_catalog::embedding_binding`, whose catalog object it
//! exercises through the store).

use medulla_table_catalog::ann_plan::{AnnMethod, VectorMetric};
use medulla_table_catalog::embedding_binding::*;
use medulla_table_store::tables::TableStore;
use medulla_tables::schema::{Column, ColumnType, TableSchema};

const SCOPE: &str = "tenant-a/actor-1";

fn model() -> ModelRef {
    ModelRef::pinned("bge-small-en-v1.5", "rev-abc123", 4, true).unwrap()
}

fn items_schema() -> TableSchema {
    TableSchema::new(
        "items",
        vec![
            Column::new("id", ColumnType::BigInt, false, true),
            Column::new("description", ColumnType::Text, true, false),
            Column::new("sku", ColumnType::Uuid, true, false),
        ],
    )
}

fn request() -> BindingRequest {
    BindingRequest::sql_column("items", "description", model(), VectorMetric::Cosine)
}

fn bound() -> (EmbeddingBinding, TableSchema) {
    let schema = items_schema();
    let binding = EmbeddingBinding::bind(SCOPE, request(), &schema).unwrap();
    (binding, schema)
}

/// Wire-First: the catalog object is reached from the REAL durable store's
/// schema, not from a schema literal a test invented.  A binding is built
/// against the schema `TableStore` actually persisted and read back, and the
/// bytes a store would write are produced through the write chokepoint.
#[test]
fn binds_against_the_schema_a_real_table_store_persisted() {
    let (store, _path) = TableStore::open_temp().unwrap();
    store.create_table(&items_schema(), false).unwrap();
    let stored = store.get_schema("items").unwrap().expect("table exists");

    let scope = store.index_scope().to_string();
    let binding = EmbeddingBinding::bind(&scope, request(), &stored).unwrap();

    let (key, bytes) = prepare_catalog_write(&binding, &scope, &stored).unwrap();
    assert!(key.starts_with(&format!("{scope}\0sql_column\0items\0")));
    assert_eq!(decode_binding(&bytes, &stored).unwrap(), binding);
    assert_eq!(binding.schema_digest, stored.schema_digest().unwrap());
    assert_eq!(binding.state, BindingState::Disabled);
}

// ── invariant 1: the model digest ──────────────────────────────────────

#[test]
fn digest_is_stamped_and_deterministic() {
    let a = model();
    let b = model();
    assert_eq!(a.digest, b.digest);
    assert_eq!(a.digest.len(), 64);
    assert_eq!(
        a.digest,
        model_digest("bge-small-en-v1.5", "rev-abc123", 4, true)
    );
}

#[test]
fn digest_changes_with_every_pinned_field() {
    let base = model().digest;
    assert_ne!(
        base,
        model_digest("bge-base-en-v1.5", "rev-abc123", 4, true)
    );
    assert_ne!(
        base,
        model_digest("bge-small-en-v1.5", "rev-def456", 4, true)
    );
    assert_ne!(
        base,
        model_digest("bge-small-en-v1.5", "rev-abc123", 8, true)
    );
    assert_ne!(
        base,
        model_digest("bge-small-en-v1.5", "rev-abc123", 4, false)
    );
}

/// A PLANTED mixed-space probe.  A query embedded by a different model than
/// the index it searches must ERROR — never return plausible neighbours.
#[test]
fn planted_mixed_digest_probe_is_a_hard_error() {
    let (binding, _schema) = bound();
    let other = ModelRef::pinned("all-MiniLM-L6-v2", "rev-zzz", 4, true).unwrap();
    let probe = StampedVector::stamp(&other, vec![0.1, 0.2, 0.3, 0.4]).unwrap();

    assert_ne!(other.digest, binding.model.digest);
    let error = binding.accept_vector(&probe).unwrap_err();
    assert!(error.contains("embedding space mismatch"), "{error}");
    assert!(error.contains(&other.digest), "{error}");
    assert!(error.contains(&binding.model.digest), "{error}");

    // The matching-digest probe is the only one accepted.
    let ok = StampedVector::stamp(&binding.model, vec![0.1, 0.2, 0.3, 0.4]).unwrap();
    binding.accept_vector(&ok).unwrap();
}

#[test]
fn a_correctly_stamped_probe_of_the_wrong_width_is_rejected() {
    let (mut binding, _schema) = bound();
    let vector = StampedVector::stamp(&binding.model, vec![0.0; 4]).unwrap();
    binding.target.dim = 8;
    let error = binding.accept_vector(&vector).unwrap_err();
    assert!(error.contains("8-dimensional"), "{error}");
}

#[test]
fn stamping_the_wrong_width_is_rejected() {
    let error = StampedVector::stamp(&model(), vec![1.0, 2.0]).unwrap_err();
    assert!(error.contains("emits 4 dimensions"), "{error}");
}

#[test]
fn a_restamped_model_record_fails_closed_on_read() {
    let (mut binding, schema) = bound();
    let bytes = encode_binding(&binding, &schema).unwrap();

    // Tamper exactly as a hand-edited catalog row would: keep the digest,
    // swap the revision it is supposed to describe.
    binding.model.revision = "rev-tampered".into();
    let tampered = rmp_serde::to_vec_named(&binding).unwrap();
    let error = decode_binding(&tampered, &schema).unwrap_err();
    assert!(error.contains("pinned fields hash to"), "{error}");

    // The untampered record still round-trips.
    decode_binding(&bytes, &schema).unwrap();
}

// ── invariant 3: dim, schema bond, source type ─────────────────────────

#[test]
fn target_dim_must_equal_model_dim() {
    let schema = items_schema();
    let mut req = request();
    req.target = TargetVector::new("description__emb", 8);
    let error = EmbeddingBinding::bind(SCOPE, req, &schema).unwrap_err();
    assert!(error.contains("8-dimensional target"), "{error}");
    assert!(error.contains("emits 4"), "{error}");
}

#[test]
fn an_existing_target_column_of_the_wrong_shape_is_rejected() {
    let mut schema = items_schema();
    schema.columns_mut().push(Column::new(
        "description__emb",
        ColumnType::Vector(Some(8)),
        true,
        false,
    ));
    let error = EmbeddingBinding::bind(SCOPE, request(), &schema).unwrap_err();
    assert!(error.contains("a vector(4) column is required"), "{error}");
}

#[test]
fn a_matching_existing_target_column_is_accepted() {
    let mut schema = items_schema();
    schema.columns_mut().push(Column::new(
        "description__emb",
        ColumnType::Vector(Some(4)),
        true,
        false,
    ));
    EmbeddingBinding::bind(SCOPE, request(), &schema).unwrap();
}

/// A stale record must fail CLOSED on read.  Unlike a secondary index there
/// is no scan to fall back to, so this is an error, not a skip.
#[test]
fn a_stale_schema_digest_fails_closed_on_every_read() {
    let (binding, schema) = bound();
    let bytes = encode_binding(&binding, &schema).unwrap();

    let mut evolved = items_schema();
    evolved
        .columns_mut()
        .push(Column::new("notes", ColumnType::Text, true, false));
    assert_ne!(
        evolved.schema_digest().unwrap(),
        schema.schema_digest().unwrap()
    );

    let error = decode_binding(&bytes, &evolved).unwrap_err();
    assert!(error.contains("schema digest mismatch"), "{error}");
    assert!(validate_binding(&binding, &evolved).is_err());
}

#[test]
fn a_binding_for_another_table_is_rejected() {
    let (mut binding, schema) = bound();
    binding.source = SourceSelector::SqlColumn {
        table: "orders".into(),
        column: "description".into(),
    };
    let error = validate_binding(&binding, &schema).unwrap_err();
    assert!(error.contains("belongs to table `orders`"), "{error}");
}

#[test]
fn only_text_and_json_columns_are_embeddable() {
    assert!(is_embeddable(ColumnType::Text));
    assert!(is_embeddable(ColumnType::Json));
    for ty in [
        ColumnType::Uuid,
        ColumnType::BigInt,
        ColumnType::Bool,
        ColumnType::Timestamp,
        ColumnType::Vector(Some(4)),
    ] {
        assert!(!is_embeddable(ty), "{ty:?} must not be embeddable");
    }
}

#[test]
fn a_non_language_source_column_is_rejected() {
    let schema = items_schema();
    let req = BindingRequest::sql_column("items", "sku", model(), VectorMetric::Cosine);
    let error = EmbeddingBinding::bind(SCOPE, req, &schema).unwrap_err();
    assert!(
        error.contains("only TEXT and JSON carry language"),
        "{error}"
    );
}

#[test]
fn an_unknown_source_column_is_rejected() {
    let schema = items_schema();
    let req = BindingRequest::sql_column("items", "absent", model(), VectorMetric::Cosine);
    let error = EmbeddingBinding::bind(SCOPE, req, &schema).unwrap_err();
    assert!(error.contains("unknown column `absent`"), "{error}");
}

#[test]
fn a_graph_source_is_refused_rather_than_persisted_unbound() {
    let (mut binding, schema) = bound();
    binding.source = SourceSelector::NodeProperty {
        label: "Document".into(),
        property: "body".into(),
    };
    let error = validate_binding(&binding, &schema).unwrap_err();
    assert!(error.contains("refused rather than"), "{error}");
}

#[test]
fn a_binding_cannot_embed_a_column_into_itself() {
    let schema = items_schema();
    let mut req = request();
    req.target = TargetVector::new("description", 4);
    let error = EmbeddingBinding::bind(SCOPE, req, &schema).unwrap_err();
    assert!(error.contains("into itself"), "{error}");
}

// ── invariant 2: tenant scope ──────────────────────────────────────────

/// The scope check runs BEFORE any bytes are produced, so a cross-tenant
/// record can never reach a write transaction.
#[test]
fn a_tenant_scope_mismatch_is_rejected_before_any_catalog_mutation() {
    let (binding, schema) = bound();
    let error = prepare_catalog_write(&binding, "tenant-b/actor-9", &schema).unwrap_err();
    assert!(error.contains("belongs to tenant scope"), "{error}");
    assert!(error.contains(SCOPE), "{error}");

    prepare_catalog_write(&binding, SCOPE, &schema).unwrap();
}

#[test]
fn the_catalog_key_separates_tenants_kinds_and_owners() {
    let (binding, _schema) = bound();
    let key = catalog_key(&binding);
    assert_eq!(
        key,
        format!("{SCOPE}\0sql_column\0items\0items.description@bge-small-en-v1.5")
    );

    let mut other_tenant = binding.clone();
    other_tenant.tenant_scope = "tenant-b/actor-9".into();
    assert_ne!(catalog_key(&other_tenant), key);
}

#[test]
fn an_empty_or_nul_bearing_scope_is_rejected() {
    let (binding, schema) = bound();
    for scope in ["", "tenant\0b"] {
        let mut candidate = binding.clone();
        candidate.tenant_scope = scope.into();
        assert!(validate_binding(&candidate, &schema).is_err(), "{scope:?}");
    }
}

#[test]
fn an_unsupported_record_version_is_rejected() {
    let (mut binding, schema) = bound();
    binding.schema_version = EMBEDDING_BINDING_SCHEMA_VERSION + 1;
    let error = validate_binding(&binding, &schema).unwrap_err();
    assert!(error.contains("unsupported schema version"), "{error}");
}

#[test]
fn a_zero_or_oversized_model_dimension_is_rejected() {
    assert!(ModelRef::pinned("m", "r", 0, true).is_err());
    assert!(ModelRef::pinned("m", "r", MAX_EMBEDDING_DIM + 1, true).is_err());
    assert!(ModelRef::pinned("m", "r", MAX_EMBEDDING_DIM, true).is_ok());
}

#[test]
fn garbage_bytes_do_not_decode_into_a_binding() {
    let schema = items_schema();
    assert!(decode_binding(&[0xff, 0x00, 0x13, 0x37], &schema).is_err());
}

#[test]
fn the_default_request_shape_matches_the_designs_naming() {
    let req = request();
    assert_eq!(req.name, "items.description@bge-small-en-v1.5");
    assert_eq!(req.target.column, "description__emb");
    assert!(req.target.hidden);
    assert_eq!(req.index, Some(AnnMethod::Hnsw));
    assert_eq!(req.maintenance, Maintenance::Incremental);
    assert_eq!(req.source.kind(), "sql_column");
    assert_eq!(req.source.owner(), "items");
    assert_eq!(req.source.qualified_name(), "items.description");
    assert_eq!(req.source.sql_table(), Some("items"));
    assert_eq!(req.source.sql_column(), Some("description"));
    assert!(!TargetVector::new("c", 4).visible().hidden);
}

#[test]
fn a_sql_expr_source_binds_without_a_single_source_column() {
    let schema = items_schema();
    let source = SourceSelector::SqlExpr {
        table: "items".into(),
        expr: "description || ' ' || sku".into(),
    };
    assert_eq!(source.sql_column(), None);
    assert_eq!(source.kind(), "sql_expr");
    let req = BindingRequest {
        name: "items.blurb@bge-small-en-v1.5".into(),
        target: TargetVector::new("blurb__emb", 4),
        source,
        model: model(),
        metric: VectorMetric::Cosine,
        index: None,
        maintenance: Maintenance::BackfillOnly,
    };
    EmbeddingBinding::bind(SCOPE, req, &schema).unwrap();
}

#[test]
fn an_oversized_expression_is_rejected_but_a_bounded_one_is_not() {
    let schema = items_schema();
    for (len, ok) in [
        (MAX_EMBEDDING_SOURCE_EXPR_BYTES, true),
        (MAX_EMBEDDING_SOURCE_EXPR_BYTES + 1, false),
    ] {
        let req = BindingRequest {
            name: "items.blurb@bge-small-en-v1.5".into(),
            source: SourceSelector::SqlExpr {
                table: "items".into(),
                expr: "d".repeat(len),
            },
            target: TargetVector::new("blurb__emb", 4),
            model: model(),
            metric: VectorMetric::Cosine,
            index: None,
            maintenance: Maintenance::Manual,
        };
        assert_eq!(EmbeddingBinding::bind(SCOPE, req, &schema).is_ok(), ok);
    }
}

#[test]
fn every_binding_state_round_trips_through_the_durable_record() {
    let (binding, schema) = bound();
    for state in [
        BindingState::Disabled,
        BindingState::Backfilling {
            done: 41,
            total: 100,
        },
        BindingState::Live,
        BindingState::Stale,
        BindingState::Failed {
            reason: "model service unreachable".into(),
        },
    ] {
        let mut candidate = binding.clone();
        candidate.state = state.clone();
        let bytes = encode_binding(&candidate, &schema).unwrap();
        assert_eq!(decode_binding(&bytes, &schema).unwrap().state, state);
    }
}
