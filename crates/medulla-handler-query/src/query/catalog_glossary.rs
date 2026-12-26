//! Glossary term search through `CatalogRead::Search` (MEDULLA-TYPED-PACKS-R801.6).
//!
//! `CatalogRead::Search` is the one catalog search path. A glossary term is a
//! `cat:CatalogGlossaryTerm` graph node, not an asset the ranked stored query reads, so the
//! search reads the caller's terms and answers a label match through
//! [`medulla_core_vocabulary::glossary::GlossaryLabelIndex`]: a word-prefix index over preferred and
//! alternative labels, so a search verifies only the terms of its rarest query word.
//!
//! The terms and their index are built once per graph version and reader, and reused until the
//! graph or the rights of the reader change, so a search never rescans every term. A term another tenant owns, or one the
//! caller may not read, is never in the list.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use medulla_catalog_types::catalog_read::{CatalogAssetRow, CATALOG_GLOSSARY_KIND};
use medulla_core_vocabulary::glossary::GlossaryLabelIndex;
use medulla_server_request_context::row_sight::{RowReads, RowSight};
use {
    medulla_catalog_source_types::glossary::GlossaryTerm,
    medulla_catalog_source_types::glossary::CAT_GLOSSARY_TERM,
};

use serde_json::Value;

use super::*;

/// The property that holds a term's whole record (`medulla-server-graph`'s glossary writer).
const RECORD_PROPERTY: &str = "record";
/// The property that holds the owning tenant of a term node.
const TENANT_PROPERTY: &str = medulla_types::tenant_identity::NODE_TENANT_PROPERTY;
/// Most term nodes one search reads.
const MAX_TERMS_READ: usize = 1_000_000;
/// Most (graph, reader) term lists kept; past it the cache is dropped and rebuilt on demand.
const MAX_CACHED_LISTS: usize = 16;

/// The terms a caller can read and their label index.
struct TermList {
    iris: Vec<String>,
    terms: Vec<GlossaryTerm>,
    index: GlossaryLabelIndex,
}

/// The graph and the reader: the caller with its rights, tenant, principal and markings
/// (MEDULLA-IDENTITY-R943).
type CacheKey = (String, String);

/// One kept term list.
struct Kept {
    version: u64,
    /// The millisecond from which time alone makes it wrong.
    until_ms: Option<u64>,
    list: Arc<TermList>,
}

type CacheEntries = HashMap<CacheKey, Kept>;

fn cache() -> &'static Mutex<CacheEntries> {
    static CACHE: OnceLock<Mutex<CacheEntries>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn build(ctx: &QueryHandlerCtx<'_>, tenant: &str) -> TermList {
    let reads = ctx
        .read_authority
        .map(|authority| RowReads::new(ctx.core, authority));
    let mut terms: Vec<(String, GlossaryTerm)> = ctx
        .core
        .get_nodes_by_label(CAT_GLOSSARY_TERM, MAX_TERMS_READ)
        .into_iter()
        .filter(|(id, blob)| {
            reads
                .as_ref()
                .is_none_or(|reads| reads.sight(id, blob) == RowSight::Full)
        })
        .filter_map(|(id, blob)| {
            let properties = medulla_types::msgpack::decode_property_object(&blob).ok()?;
            // The engine stamps the tenant's opaque scope form on every node, while
            // the reader's tenant is the raw claims tenant: compare the two by
            // canonical identity, so both spellings are one tenant.
            if !properties
                .get(TENANT_PROPERTY)
                .and_then(Value::as_str)
                .is_some_and(|stamped| medulla_types::tenant_identity::same_tenant(stamped, tenant))
            {
                return None;
            }
            let record = properties.get(RECORD_PROPERTY).and_then(Value::as_str)?;
            let term = serde_json::from_str::<GlossaryTerm>(record).ok()?;
            Some((id, term))
        })
        .collect();
    terms.sort_by(|a, b| a.0.cmp(&b.0));
    let (iris, terms): (Vec<String>, Vec<GlossaryTerm>) = terms.into_iter().unzip();
    let index = GlossaryLabelIndex::build(&terms);
    TermList { iris, terms, index }
}

/// Everything the visibility of a term is decided by, as one key.
fn reader_key(ctx: &QueryHandlerCtx<'_>, tenant: &str) -> String {
    #[cfg(feature = "security")]
    let reader = ctx.read_authority.map_or_else(
        || ctx.rls.read_key(ctx.caller),
        medulla_server_request_context::carrier::GraphReadAuthority::view_cache_key,
    );
    #[cfg(not(feature = "security"))]
    let reader = ctx.caller;
    format!("{tenant}\0{reader}")
}

/// The caller's term list at the graph's current version, built at most once per version.
fn term_list(ctx: &QueryHandlerCtx<'_>, tenant: &str) -> Arc<TermList> {
    let version = ctx.core.version();
    let key = (ctx.graph_name.to_string(), reader_key(ctx, tenant));
    if let Ok(cached) = cache().lock() {
        if let Some(kept) = cached.get(&key) {
            if kept.version == version && !medulla_query_cache::time_is_up(kept.until_ms) {
                return Arc::clone(&kept.list);
            }
        }
    }
    let list = Arc::new(build(ctx, tenant));
    let until_ms = ctx
        .core
        .rows_end_at_ms(list.iris.iter().map(String::as_str));
    if let Ok(mut cached) = cache().lock() {
        if cached.len() >= MAX_CACHED_LISTS {
            cached.clear();
        }
        cached.insert(
            key,
            Kept {
                version,
                until_ms,
                list: Arc::clone(&list),
            },
        );
    }
    list
}

/// The caller's glossary terms whose labels match `text`, as asset rows ordered by term IRI.
pub(super) fn matching_terms(ctx: &QueryHandlerCtx<'_>, text: &str) -> Vec<CatalogAssetRow> {
    let tenant = super::stored_query::reader_of(ctx).tenant;
    let list = term_list(ctx, &tenant);
    list.index
        .search(&list.terms, text)
        .into_iter()
        .filter_map(|position| Some((list.iris.get(position)?, list.terms.get(position)?)))
        .map(|(iri, term)| CatalogAssetRow {
            asset: iri.clone(),
            kind: CATALOG_GLOSSARY_KIND.to_string(),
            name: Some(term.pref_label.clone()),
            owner: None,
            score: None,
        })
        .collect()
}
