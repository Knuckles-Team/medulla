// The served bookmark proofs (MEDULLA-MEDIA-VOCAB-R001.102.2 to R001.102.4): bookmark envelopes are
// ingested through `SourceIngest` into a graph whose pack declares `Bookmark`, the pack import
// authors the tenant's `bookmark` semantic binding, S1 is completed for the graph-sourced
// binding, the live-generation helper drives S2 to S6, and search and relations are then called
// as a `kg:read` reader. The query embedding of a search is the helper's deterministic vector
// of the entity it should rank first.

use std::collections::BTreeSet;
use std::sync::Arc;

use medulla_exec::exec::HashEmbedder;
use medulla_index_types::semantic_index::SemanticSourceSelector;
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_server_api::state::TextEmbedderOverride;
use medulla_server_api_knob_config::knob_config;
use medulla_server_ops::api::query_txn::query_support::{HASH_ENCODER_ID, TEXT_ENCODER_REVISION};
use medulla_types_contract::bookmark_query::{
    BookmarkEdge, BookmarkQueryLimitPolicy, BookmarkRelationsRequest, BookmarkRelationsResult,
    BookmarkSearchResult, BookmarkSemanticSearchRequest,
};
use serde_json::{json, Value};

use medulla_served_test_harness::connector_pack_harness::{ok, Served, OTHER_TENANT, TENANT};
use medulla_served_test_harness::semantic_live_generation::{
    binding_of, complete_graph_source_s1, drive_generation_to_live, entity_vector,
};

const CONNECTOR: &str = "bookmark-source";
const STREAM: &str = "bookmarks";
const BINDING: &str = "bookmark";
/// The lowered read window of the snapshot journey, in edges (knob `bookmark.relations_window`).
const WINDOW: u32 = 8;

/// The policy of a plain call: room for every hit, edge and byte the journeys produce.
fn policy(max_hits: u32, max_relationships: u32) -> BookmarkQueryLimitPolicy {
    BookmarkQueryLimitPolicy {
        max_hits,
        max_relationships,
        max_response_bytes: 1 << 20,
    }
}

/// The link-bearing fields of a bookmark envelope; an absent kind is empty.
struct Links<'a> {
    hashtags: &'a [&'a str],
    mentions: &'a [&'a str],
    tools: &'a [&'a str],
    urls: &'a [&'a str],
    domains: Value,
}

impl Default for Links<'_> {
    fn default() -> Self {
        Self {
            hashtags: &[],
            mentions: &[],
            tools: &[],
            urls: &[],
            domains: json!([]),
        }
    }
}

/// One bookmark envelope: the keys of the connector's bookmark payload.
fn envelope(key: &str, offset: u64, text: &str, links: Links<'_>) -> (String, Value) {
    let Links {
        hashtags,
        mentions,
        tools,
        urls,
        domains,
    } = links;
    (
        format!("record-{key}"),
        json!({
            "bookmark_id": format!("bm-{key}"),
            "record_key": key,
            "text": text,
            // The served harness pack maps the source field `body` to the document text; a
            // `Bookmark` extends `Document`, and a document record with no text is quarantined.
            "body": text,
            "source_offset": offset,
            "file_sha256": format!("{:0>64}", format!("{key}f11e")),
            "export_revision": "export-1",
            "vocabulary_revision": "vocabulary-1",
            "vocabulary_sha256": "0".repeat(64),
            "hashtags": hashtags,
            "mentions": mentions,
            "tools": tools,
            "urls": urls,
            "domains": domains,
        }),
    )
}

/// Two bookmarks of different metadata: the first names no account and the second carries a
/// domain with no label and no tool or url.
fn two_bookmarks() -> Vec<(String, Value)> {
    vec![
        envelope(
            "alpha",
            1,
            "a note on rust ownership",
            Links {
                hashtags: &["rust"],
                tools: &["cargo"],
                urls: &["https://a.example/x"],
                domains: json!([["a.example", "A Site"]]),
                ..Links::default()
            },
        ),
        envelope(
            "beta",
            2,
            "a talk on wasm components",
            Links {
                hashtags: &["rust", "wasm"],
                mentions: &["bob"],
                domains: json!([["b.example", null]]),
                ..Links::default()
            },
        ),
    ]
}

/// A served state with the bookmark index live over `bookmarks`.
struct Journey {
    served: Served,
    live_generation: u64,
    dimension: usize,
    /// `(node id, source entity id)` in the order of `bookmarks`.
    nodes: Vec<(String, String)>,
    ingest_receipt_id: String,
}

fn node_id_of(record: &(String, Value)) -> String {
    format!("bookmark:{}", record.1["record_key"].as_str().unwrap())
}

impl Journey {
    /// Ingest `bookmarks` into `graph`, complete S1 for the graph-sourced binding the pack
    /// import authored and drive the generation to live.
    async fn live(graph: &str, bookmarks: &[(String, Value)]) -> Self {
        // The text embedder is injected into this state alone; no process variable is set.
        let embedder = TextEmbedderOverride::new(
            Arc::new(HashEmbedder::default()),
            HASH_ENCODER_ID,
            HASH_ENCODER_ID,
            TEXT_ENCODER_REVISION,
        )
        .expect("the hash embedder embeds text");
        let served = Served::provisioned_activating(
            graph,
            CONNECTOR,
            &[(STREAM, "Bookmark")],
            graph,
            Some(embedder),
        )
        .await;
        served.subscribe_source_dirty().await;
        let binding = binding_of(&served, BINDING).await;
        let receipt = served.ingest(STREAM, &as_records(bookmarks)).await;
        let dirty = served.source_dirty_records().await;
        assert_eq!(dirty.len(), 1, "one commit wakes the bound source once");
        complete_graph_source_s1(&served, BINDING, &dirty[0]).await;
        let live_generation = drive_generation_to_live(&served, BINDING).await;
        let SemanticSourceSelector::GraphTextPropertyRef(selector) = &binding.source_selector
        else {
            panic!("the bookmark binding is built from a graph property");
        };
        assert_eq!(selector.graph_id, graph);
        let node_ids: Vec<String> = bookmarks.iter().map(node_id_of).collect();
        let entities = medulla_h_retrieve::bookmark::entity_node_map(
            selector,
            &binding.tenant_id,
            node_ids.clone(),
        );
        let nodes = node_ids
            .into_iter()
            .map(|node| {
                let entity = entities
                    .iter()
                    .find(|(_, candidate)| **candidate == node)
                    .map(|(entity, _)| entity.clone())
                    .expect("every bookmark node has a source entity");
                (node, entity)
            })
            .collect();
        Self {
            served,
            live_generation,
            dimension: binding.dimension as usize,
            nodes,
            ingest_receipt_id: receipt.receipt_id,
        }
    }

    /// The query embedding that ranks bookmark `at` first.
    fn query_for(&self, at: usize) -> Vec<f32> {
        entity_vector(self.dimension, &self.nodes[at].1)
    }

    async fn search_as(
        &self,
        tenant: &str,
        scopes: &[&str],
        request: BookmarkSemanticSearchRequest,
    ) -> Response {
        self.served
            .verified(
                tenant,
                scopes,
                Method::BookmarkSemanticSearch {
                    request: Box::new(request),
                },
            )
            .await
    }

    async fn search(&self, request: BookmarkSemanticSearchRequest) -> BookmarkSearchResult {
        ok(
            "BookmarkSemanticSearch",
            self.search_as(TENANT, &["kg:read"], request).await,
        )
    }

    async fn relations_as(
        &self,
        tenant: &str,
        scopes: &[&str],
        request: BookmarkRelationsRequest,
    ) -> Response {
        self.served
            .verified(
                tenant,
                scopes,
                Method::BookmarkRelations {
                    request: Box::new(request),
                },
            )
            .await
    }

    async fn relations_for(
        &self,
        principal: &str,
        request: BookmarkRelationsRequest,
    ) -> BookmarkRelationsResult {
        ok(
            "BookmarkRelations as a registered reader",
            self.served
                .verified_as(
                    principal,
                    TENANT,
                    &["kg:read"],
                    Method::BookmarkRelations {
                        request: Box::new(request),
                    },
                )
                .await,
        )
    }

    async fn relations(&self, request: BookmarkRelationsRequest) -> BookmarkRelationsResult {
        ok(
            "BookmarkRelations",
            self.relations_as(TENANT, &["kg:read"], request).await,
        )
    }
}

fn as_records(bookmarks: &[(String, Value)]) -> Vec<(&str, Value)> {
    bookmarks
        .iter()
        .map(|(record_id, payload)| (record_id.as_str(), payload.clone()))
        .collect()
}

fn search_request(
    query_embedding: Vec<f32>,
    max_hits: u32,
    cursor: Option<String>,
) -> BookmarkSemanticSearchRequest {
    BookmarkSemanticSearchRequest {
        query_embedding,
        query_text: None,
        source_ids: Vec::new(),
        limit_policy: policy(max_hits, 100),
        cursor,
    }
}

fn relations_request(
    node_ids: Vec<String>,
    max_relationships: u32,
    cursor: Option<String>,
) -> BookmarkRelationsRequest {
    BookmarkRelationsRequest {
        node_ids,
        limit_policy: policy(10, max_relationships),
        cursor,
    }
}

/// The refusal a response carries, `CODE: reason`.
fn refusal_of(label: &str, response: Response) -> String {
    assert!(
        response.result.is_none(),
        "{label} must not answer: {response:?}"
    );
    let detail = response
        .error_detail
        .unwrap_or_else(|| panic!("{label} was accepted but must be refused"));
    format!("{}: {detail}", response.error.unwrap_or_default())
}

/// `(source, target, relationship)` of each edge, sorted.
fn edge_set(edges: &[BookmarkEdge]) -> BTreeSet<(String, String, String)> {
    edges
        .iter()
        .map(|edge| {
            (
                edge.source_node_id.clone(),
                edge.target_node_id.clone(),
                edge.relationship.clone(),
            )
        })
        .collect()
}

/// The edges ingest writes for `two_bookmarks`.
fn expected_edges() -> BTreeSet<(String, String, String)> {
    [
        ("bookmark:alpha", "hashtag:rust", "taggedWith"),
        ("bookmark:alpha", "tool:cargo", "usesTool"),
        ("bookmark:alpha", "domain:a.example", "linksToDomain"),
        ("bookmark:beta", "hashtag:rust", "taggedWith"),
        ("bookmark:beta", "hashtag:wasm", "taggedWith"),
        ("bookmark:beta", "account:bob", "mentionsAccount"),
        ("bookmark:beta", "domain:b.example", "linksToDomain"),
    ]
    .into_iter()
    .map(|(source, target, relationship)| {
        (
            source.to_string(),
            target.to_string(),
            relationship.to_string(),
        )
    })
    .collect()
}

// spec: MEDULLA-MEDIA-VOCAB-R001.102.2
#[tokio::test]
async fn search_pages_with_bound_cursor_and_unknown_metadata() {
    let bookmarks = two_bookmarks();
    let journey = Journey::live("bookmark-proof-search", &bookmarks).await;
    assert!(journey.live_generation >= 1);

    // Page one holds the bookmark the query embedding names, and its last hit carries the cursor.
    let first = journey
        .search(search_request(journey.query_for(0), 1, None))
        .await;
    assert_eq!(first.hits.len(), 1);
    let alpha = &first.hits[0];
    assert_eq!(alpha.id, "bookmark:alpha");
    assert!(
        alpha.score > 0.99,
        "the query is the entity's own vector: {}",
        alpha.score
    );
    assert_eq!(alpha.unknown_keys, vec!["mentions".to_string()]);
    assert_eq!(alpha.provenance["hashtags"], r#"["rust"]"#);
    assert!(alpha.provenance.contains_key("file_sha256"));
    assert_eq!(
        alpha.provenance["source_revision"],
        alpha.provenance["file_sha256"]
    );
    assert!(
        alpha.provenance.get("mentions").map(String::as_str) == Some("[]"),
        "the empty list is stored as written and reported unknown: {:?}",
        alpha.provenance
    );
    let cursor = alpha
        .cursor
        .clone()
        .expect("a truncated page carries a cursor");
    assert_eq!(first.binding.index_revision, journey.live_generation);
    assert_eq!(first.binding.source_ids.len(), 1);
    assert!(!first.binding.ingestion_receipt_id.is_empty());

    // The cursor opens the second page of the same query.
    let second = journey
        .search(search_request(
            journey.query_for(0),
            1,
            Some(cursor.clone()),
        ))
        .await;
    assert_eq!(second.hits.len(), 1);
    let beta = &second.hits[0];
    assert_eq!(beta.id, "bookmark:beta");
    assert_eq!(
        beta.unknown_keys,
        vec![
            "domains".to_string(),
            "tools".to_string(),
            "urls".to_string()
        ],
        "an absent, empty or unlabelled key is unknown, sorted"
    );
    assert!(beta.cursor.is_none(), "the last page carries no cursor");
    assert_eq!(second.binding.query_digest, first.binding.query_digest);

    // A cursor of another query fails its MAC.
    let other_query = journey
        .search_as(
            TENANT,
            &["kg:read"],
            search_request(journey.query_for(1), 1, Some(cursor.clone())),
        )
        .await;
    assert!(refusal_of("a cursor of another query", other_query).contains("BOOKMARK_INDEX_STALE"));

    // A commit changes the graph snapshot the cursor was bound to.
    let late = envelope(
        "gamma",
        3,
        "a post on sqlite internals",
        Links {
            hashtags: &["sqlite"],
            ..Links::default()
        },
    );
    journey.served.ingest(STREAM, &as_records(&[late])).await;
    let changed = journey
        .search_as(
            TENANT,
            &["kg:read"],
            search_request(journey.query_for(0), 1, Some(cursor)),
        )
        .await;
    assert!(refusal_of("a cursor of an older snapshot", changed).contains("BOOKMARK_INDEX_STALE"));
}

// spec: MEDULLA-MEDIA-VOCAB-R001.102.3
#[tokio::test]
async fn relations_hide_denied_edges_and_counts() {
    let bookmarks = two_bookmarks();
    let journey = Journey::live("bookmark-proof-relations", &bookmarks).await;
    let node_ids: Vec<String> = journey.nodes.iter().map(|(node, _)| node.clone()).collect();

    // The reader sees every edge leaving the two bookmarks, with no mindmap provenance.
    let all = journey
        .relations(relations_request(node_ids.clone(), 100, None))
        .await;
    assert_eq!(edge_set(&all.edges), expected_edges());
    assert_eq!(
        all.edges.len(),
        expected_edges().len(),
        "no edge is repeated"
    );
    assert!(all
        .edges
        .iter()
        .all(|edge| edge.provenance.is_none() && edge.cursor.is_none()));
    assert_eq!(all.binding.index_revision, journey.live_generation);

    // A page of three holds exactly three edges, and the cursors walk the same set.
    let mut paged = Vec::new();
    let mut cursor = None;
    loop {
        let page = journey
            .relations(relations_request(node_ids.clone(), 3, cursor.take()))
            .await;
        assert!(page.edges.len() <= 3);
        cursor = page.edges.last().and_then(|edge| edge.cursor.clone());
        paged.extend(page.edges);
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(paged.len(), expected_edges().len());
    assert_eq!(edge_set(&paged), expected_edges());

    // A caller without `kg:read` gets a refusal, never an empty or partial edge list.
    let denied = journey
        .relations_as(TENANT, &[], relations_request(node_ids.clone(), 100, None))
        .await;
    assert!(
        denied.error.is_some() && denied.result.is_none(),
        "{denied:?}"
    );

    // Another tenant reads none of this tenant's bookmarks.
    let foreign = journey
        .relations_as(
            OTHER_TENANT,
            &["kg:read"],
            relations_request(node_ids.clone(), 100, None),
        )
        .await;
    assert!(
        foreign.error.is_some() && foreign.result.is_none(),
        "{foreign:?}"
    );

    // Equal scope, equal result: the administrator and the reader see the same edges.
    let as_admin: BookmarkRelationsResult = ok(
        "BookmarkRelations as the administrator",
        journey
            .served
            .call_on(
                journey.served.graph(),
                "bookmark-relations-admin",
                Method::BookmarkRelations {
                    request: Box::new(relations_request(node_ids.clone(), 100, None)),
                },
            )
            .await,
    );
    assert_eq!(as_admin.edges, all.edges);
    assert_eq!(as_admin.binding, all.binding);

    // A row-policy-denied edge: a registered reader sees no edge of rows without a visibility,
    // every edge once the rows are shared with the tenant, then none that leaves toward or from
    // a row it may not read, and no count includes one.
    const READER: &str = "bookmark-reader";
    const DENIED: &str = "domain:b.example";
    journey.served.register_reader(READER).await;
    // Registration alone holds no grant (the harness models the request boundary's unseen
    // principal); the reader is provisioned the ingest graph's read the way an operator does.
    journey.served.grant_graph_read(READER).await;
    let unshared = journey
        .relations_for(READER, relations_request(node_ids.clone(), 100, None))
        .await;
    assert!(unshared.edges.is_empty(), "{:?}", unshared.edges);
    let rows: BTreeSet<String> = expected_edges()
        .into_iter()
        .flat_map(|(source, target, _)| [source, target])
        .collect();
    for row in &rows {
        journey.served.share_row(row).await;
    }
    let before = journey
        .relations_for(READER, relations_request(node_ids.clone(), 100, None))
        .await;
    assert_eq!(edge_set(&before.edges), expected_edges());
    journey.served.deny_row(DENIED, "bookmark-owner").await;
    let mut visible = expected_edges();
    assert!(visible.remove(&(
        "bookmark:beta".to_string(),
        DENIED.to_string(),
        "linksToDomain".to_string(),
    )));
    let after = journey
        .relations_for(READER, relations_request(node_ids.clone(), 100, None))
        .await;
    assert_eq!(edge_set(&after.edges), visible);
    assert_eq!(
        after.edges.len(),
        visible.len(),
        "a denied edge is not counted"
    );
    // Pages of two hold the same visible edges, with no gap where the denied edge was.
    let mut paged = Vec::new();
    let mut cursor = None;
    loop {
        let page = journey
            .relations_for(
                READER,
                relations_request(node_ids.clone(), 2, cursor.take()),
            )
            .await;
        cursor = page.edges.last().and_then(|edge| edge.cursor.clone());
        paged.extend(page.edges);
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(paged.len(), visible.len());
    assert_eq!(edge_set(&paged), visible);
    // The System administrator is bound by no row rule and still reads every edge.
    let admin_after = journey
        .relations(relations_request(node_ids.clone(), 100, None))
        .await;
    assert_eq!(edge_set(&admin_after.edges), expected_edges());

    // A source record that a group opens is there for a member of the group, who sees no row
    // of the group itself (MEDULLA-IDENTITY-R944).
    let mut opened = journey
        .served
        .properties(DENIED)
        .await
        .expect("the row exists");
    for key in ["_owner_id", "_shared_scope"] {
        opened.remove(key);
    }
    opened.insert("source_access_public".to_string(), json!(false));
    opened.insert("source_classification".to_string(), json!("internal"));
    opened.insert("source_access_read_roles".to_string(), json!(["group:eng"]));
    opened.insert("_brought_in_by".to_string(), json!("connector"));
    write_row(&journey, DENIED, Value::Object(opened)).await;
    let members = |members: &[&str]| {
        json!({
            "type": "SourceGroup", "group_id": "eng", "members": members,
            "_brought_in_by": "connector",
        })
    };
    for (member, expected) in [("somebody-else", &visible), (READER, &expected_edges())] {
        write_row(&journey, "source_group:eng", members(&[member])).await;
        let read = journey
            .relations_for(READER, relations_request(node_ids.clone(), 100, None))
            .await;
        assert_eq!(&edge_set(&read.edges), expected, "the group holds {member}");
    }

    // The policies of the graph bind the reader, who does not see the row of the policy
    // (MEDULLA-FEDERATED-QUERY-R706.4).
    let policy_row = json!({
        "type": "QueryPolicy", "kind": "mask", "tag": "pii.unregistered", "method": "redact",
        "principals_exempt": [], "_shared_scope": "private", "_owner_id": "bookmark-owner",
    });
    write_row(&journey, "policy-closed", policy_row).await;
    let bound = journey
        .served
        .verified_as(
            READER,
            TENANT,
            &["kg:read"],
            Method::BookmarkRelations {
                request: Box::new(relations_request(node_ids.clone(), 100, None)),
            },
        )
        .await;
    assert!(refusal_of("a read under a broken policy", bound).contains("POLICY_TAG_UNKNOWN"));
}

/// Put the whole row `node_id` into the graph, as the engine holds it after its own write.
async fn write_row(journey: &Journey, node_id: &str, properties: Value) {
    let state = journey.served.state().read().await;
    let core = state
        .registry
        .get(journey.served.graph())
        .expect("the graph is loaded")
        .core
        .clone();
    let row = rmp_serde::to_vec_named(&properties).expect("encode the row");
    core.add_node(node_id.to_string(), row);
    core.mark_dirty();
}

// spec: MEDULLA-MEDIA-VOCAB-R001.102.4
#[tokio::test]
async fn ingest_search_and_relations_share_one_snapshot() {
    // The read window is a knob read once per process, so it is lowered before the first call;
    // this test runs in its own process. Eight edges fit a window; the journey's reads are
    // pages of at most eight.
    let loaded =
        knob_config::load_knobs(&[format!("bookmark.relations_window={WINDOW}")], |_| None)
            .expect("the window knob loads");
    knob_config::install(loaded);
    assert_eq!(
        knob_config::knobs().bookmark_relations_window,
        WINDOW as u64
    );

    let bookmarks = two_bookmarks();
    let journey = Journey::live("bookmark-proof-snapshot", &bookmarks).await;

    let found = journey
        .search(search_request(journey.query_for(1), 2, None))
        .await;
    assert_eq!(found.hits.len(), 2);
    assert_eq!(found.hits[0].id, "bookmark:beta");
    let hit_ids: Vec<String> = found.hits.iter().map(|hit| hit.id.clone()).collect();
    let related = journey
        .relations(relations_request(hit_ids.clone(), WINDOW, None))
        .await;
    assert_eq!(edge_set(&related.edges), expected_edges());

    // Both answers read one index revision, one graph snapshot and one authorization revision,
    // and name the source receipt of the ingested nodes.
    let (search, relations) = (&found.binding, &related.binding);
    assert_eq!(search.index_revision, journey.live_generation);
    assert_eq!(search.index_revision, relations.index_revision);
    assert_eq!(
        search.graph_snapshot_revision,
        relations.graph_snapshot_revision
    );
    assert_eq!(
        search.authorization_revision,
        relations.authorization_revision
    );
    assert_eq!(search.source_ids, relations.source_ids);
    assert_eq!(search.ingestion_receipt_id, relations.ingestion_receipt_id);
    assert_eq!(
        search.ingestion_receipt_digest,
        relations.ingestion_receipt_digest
    );
    assert_eq!(search.source_revision, relations.source_revision);
    assert!(!search.ingestion_receipt_id.is_empty());
    assert!(!journey.ingest_receipt_id.is_empty());
    assert!(!search.source_ids.is_empty());
    assert_eq!(
        search.source_revision, found.hits[0].provenance["file_sha256"],
        "the receipt of the newest node by source offset is reported"
    );

    // Re-ingesting the same records writes the same nodes and edges: nothing is duplicated.
    journey.served.ingest(STREAM, &as_records(&bookmarks)).await;
    let again = journey
        .relations_as(
            TENANT,
            &["kg:read"],
            relations_request(hit_ids.clone(), WINDOW, None),
        )
        .await;
    let again: BookmarkRelationsResult = ok("BookmarkRelations after the re-ingest", again);
    assert_eq!(again.edges.len(), expected_edges().len());
    assert_eq!(edge_set(&again.edges), expected_edges());
    assert!(
        again.binding.graph_snapshot_revision > relations.graph_snapshot_revision,
        "the re-ingest is a new snapshot"
    );

    // Refusals: each is a named code, never an empty or truncated success.
    let mut invalid = search_request(journey.query_for(0), 1, None);
    invalid.limit_policy.max_hits = 0;
    let refused = refusal_of(
        "a zero limit",
        journey.search_as(TENANT, &["kg:read"], invalid).await,
    );
    assert!(refused.contains("BOOKMARK_POLICY_INVALID"), "{refused}");

    let mut small = search_request(journey.query_for(0), 2, None);
    small.limit_policy.max_response_bytes = 1;
    let refused = refusal_of(
        "a response above its byte limit",
        journey.search_as(TENANT, &["kg:read"], small).await,
    );
    assert!(refused.contains("BOOKMARK_RESPONSE_TOO_LARGE"), "{refused}");

    let mut oversized = relations_request(hit_ids, WINDOW, None);
    oversized.limit_policy.max_hits = 1;
    let refused = refusal_of(
        "more node ids than max_hits",
        journey.relations_as(TENANT, &["kg:read"], oversized).await,
    );
    assert!(refused.contains("BOOKMARK_LIMIT_EXCEEDED"), "{refused}");

    let first = journey
        .search(search_request(journey.query_for(0), 1, None))
        .await;
    let stale_cursor = first.hits[0].cursor.clone().expect("a truncated page");
    journey
        .served
        .ingest(
            STREAM,
            &as_records(&[envelope(
                "delta",
                4,
                "a thread on vector indexes",
                Links {
                    hashtags: &["ann"],
                    ..Links::default()
                },
            )]),
        )
        .await;
    let refused = refusal_of(
        "a cursor of an older snapshot",
        journey
            .search_as(
                TENANT,
                &["kg:read"],
                search_request(journey.query_for(0), 1, Some(stale_cursor)),
            )
            .await,
    );
    assert!(refused.contains("BOOKMARK_INDEX_STALE"), "{refused}");

    // Another tenant has no bookmark index: it is refused, and sees none of the hits.
    let foreign = journey
        .search_as(
            OTHER_TENANT,
            &["kg:read"],
            search_request(journey.query_for(0), 2, None),
        )
        .await;
    assert!(
        foreign.error.is_some() && foreign.result.is_none(),
        "{foreign:?}"
    );

    // The read window: a page that lies beyond it refuses, and so does an answer above it,
    // never a truncated success. Two more bookmarks bring the edges to eleven, over the eight.
    let over_page = journey
        .relations_as(
            TENANT,
            &["kg:read"],
            relations_request(vec!["bookmark:alpha".to_string()], WINDOW + 1, None),
        )
        .await;
    let refused = refusal_of("a page beyond the window", over_page);
    assert!(refused.contains("BOOKMARK_LIMIT_EXCEEDED"), "{refused}");

    journey
        .served
        .ingest(
            STREAM,
            &as_records(&[envelope(
                "epsilon",
                5,
                "a note on three tags",
                Links {
                    hashtags: &["one", "two", "three"],
                    ..Links::default()
                },
            )]),
        )
        .await;
    let all_ids = ["alpha", "beta", "delta", "epsilon"]
        .map(|key| format!("bookmark:{key}"))
        .to_vec();
    let over_answer = relations_request(all_ids, WINDOW, None);
    let refused = refusal_of(
        "an answer above the window",
        journey
            .relations_as(TENANT, &["kg:read"], over_answer)
            .await,
    );
    assert!(refused.contains("BOOKMARK_LIMIT_EXCEEDED"), "{refused}");
}

// spec: MEDULLA-MEDIA-VOCAB-R001.102.5
#[tokio::test]
async fn a_text_query_is_embedded_with_the_index_model_and_binds_the_embedder() {
    let bookmarks = two_bookmarks();
    let journey = Journey::live("bookmark-proof-text-query", &bookmarks).await;
    let model_id = binding_of(&journey.served, BINDING).await.model_id;

    // A text query is embedded with the model of the index, and the answer names that model.
    let mut by_text = search_request(Vec::new(), 2, None);
    by_text.query_text = Some("a note on rust ownership".to_string());
    let answered = journey.search(by_text.clone()).await;
    assert_eq!(answered.binding.embedder.model_id, model_id);
    assert_eq!(
        answered.binding.embedder.dimension as usize,
        journey.dimension
    );
    assert_eq!(answered.binding.index_revision, journey.live_generation);

    // A supplied embedding is checked against the same model and dimension.
    let by_vector = journey
        .search(search_request(journey.query_for(0), 2, None))
        .await;
    assert_eq!(by_vector.binding.embedder, answered.binding.embedder);

    // A vector of another width refuses before any probe.
    let narrow = journey
        .search_as(
            TENANT,
            &["kg:read"],
            search_request(vec![0.5; journey.dimension + 1], 2, None),
        )
        .await;
    let narrow = refusal_of("a vector of another width", narrow);
    assert!(narrow.contains("BOOKMARK_EMBEDDING_DIMENSION"), "{narrow}");

    // Both forms, neither form and an unusable text refuse as invalid arguments.
    let mut both = by_text.clone();
    both.query_embedding = journey.query_for(0);
    let mut neither = by_text.clone();
    neither.query_text = None;
    let mut control = by_text.clone();
    control.query_text = Some("tab\there".to_string());
    for (label, request) in [("both", both), ("neither", neither), ("control", control)] {
        let refused = journey.search_as(TENANT, &["kg:read"], request).await;
        assert!(
            refusal_of(label, refused).contains("INVALID_ARGUMENT"),
            "{label}"
        );
    }
}
