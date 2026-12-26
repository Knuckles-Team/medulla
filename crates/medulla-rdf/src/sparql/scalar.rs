use super::*;

// ── MEDULLA-127 helpers: hashing, non-deterministic sources, date-time, URI encoding ──

/// Hex-encoded digest of `input` for the SPARQL hash built-ins (CONCEPT:MEDULLA-KG.ontology.concept-4). The
/// `sha2::Digest` bound is the shared RustCrypto `digest::Digest` trait (re-exported by
/// `md-5`/`sha1`/`sha2` at the same 0.10 line), so it accepts `Md5`/`Sha1`/`Sha2*`.
#[cfg(feature = "sparql-hash")]
pub(super) fn hash_hex<D: sha2::Digest>(input: &str) -> String {
    use std::fmt::Write as _;
    let out = D::digest(input.as_bytes());
    let mut s = String::with_capacity(out.len() * 2);
    for b in out {
        let _ = write!(s, "{b:02x}");
    }
    s
}

/// Global PRNG state for the non-deterministic built-ins (`RAND`/`UUID`/`STRUUID`/
/// arg-less `BNODE`). NOT cryptographic and deliberately kept off any cached path.
pub(super) static RNG_STATE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// SplitMix64 mixed with the wall clock + a monotonic counter — a cheap, dependency-free
/// non-deterministic source. Sufficient for SPARQL RAND/UUID (which need no crypto grade).
pub(super) fn next_rand_u64() -> u64 {
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let mut x =
        RNG_STATE.fetch_add(0x9E37_79B9_7F4A_7C15, std::sync::atomic::Ordering::Relaxed) ^ t;
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// A 53-bit-mantissa double in `[0, 1)` for `RAND()`.
pub(super) fn rand_f64() -> f64 {
    (next_rand_u64() >> 11) as f64 / ((1u64 << 53) as f64)
}

/// A fresh opaque id for arg-less `BNODE()`.
pub(super) fn fresh_id() -> u64 {
    next_rand_u64()
}

/// A blank-node label reduced to `[A-Za-z0-9_]` so `BNODE(str)` yields a legal label.
pub(super) fn sanitize_bnode_label(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        format!("b{:x}", fresh_id())
    } else {
        cleaned
    }
}

/// An RFC-4122 v4 UUID string (used by `UUID()`/`STRUUID()`).
pub(super) fn fresh_uuid() -> String {
    let (a, b) = (next_rand_u64(), next_rand_u64());
    let bytes = [
        (a >> 56) as u8,
        (a >> 48) as u8,
        (a >> 40) as u8,
        (a >> 32) as u8,
        (a >> 24) as u8,
        (a >> 16) as u8,
        (((a >> 8) as u8) & 0x0f) | 0x40, // version 4
        a as u8,
        (((b >> 56) as u8) & 0x3f) | 0x80, // variant 10xx
        (b >> 48) as u8,
        (b >> 40) as u8,
        (b >> 32) as u8,
        (b >> 24) as u8,
        (b >> 16) as u8,
        (b >> 8) as u8,
        b as u8,
    ];
    let mut s = String::with_capacity(36);
    use std::fmt::Write as _;
    for (i, byte) in bytes.iter().enumerate() {
        if matches!(i, 4 | 6 | 8 | 10) {
            s.push('-');
        }
        let _ = write!(s, "{byte:02x}");
    }
    s
}

/// Percent-encode per SPARQL `ENCODE_FOR_URI` (unreserved set `A-Za-z0-9-_.~` pass through).
pub(super) fn encode_for_uri(s: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => {
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
    out
}

/// Decomposed xsd:dateTime / xsd:date fields for the accessor built-ins.
pub(super) struct DateTimeParts {
    pub(super) year: i64,
    pub(super) month: u32,
    pub(super) day: u32,
    pub(super) hour: u32,
    pub(super) minute: u32,
    pub(super) second: f64,
    /// The timezone lexical exactly as written (`""`, `"Z"`, `"+01:00"`, `"-05:00"`).
    pub(super) tz: String,
}

/// Parse an xsd:dateTime (or xsd:date) lexical enough to serve YEAR..SECONDS/TZ/TIMEZONE.
pub(super) fn parse_datetime(s: &str) -> Option<DateTimeParts> {
    let s = s.trim();
    let (neg, rest) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s),
    };
    let (date_part, time_part) = match rest.split_once('T') {
        Some((d, t)) => (d, Some(t)),
        None => (rest, None),
    };
    let mut di = date_part.split('-');
    let year: i64 = di.next()?.parse().ok()?;
    let month: u32 = di.next()?.parse().ok()?;
    let day: u32 = di.next()?.parse().ok()?;
    let (mut hour, mut minute, mut second, mut tz) = (0u32, 0u32, 0.0f64, String::new());
    if let Some(tp) = time_part {
        // Split off the timezone: `Z`/`+..` is unambiguous; a trailing `-..` is the tz.
        let (hms, tzs) = if let Some(i) = tp.find(['Z', '+']) {
            (&tp[..i], tp[i..].to_string())
        } else if let Some(i) = tp.rfind('-') {
            (&tp[..i], tp[i..].to_string())
        } else {
            (tp, String::new())
        };
        tz = tzs;
        let mut ti = hms.split(':');
        hour = ti.next()?.parse().ok()?;
        minute = ti.next()?.parse().ok()?;
        second = ti.next().unwrap_or("0").parse().ok()?;
    }
    Some(DateTimeParts {
        year: if neg { -year } else { year },
        month,
        day,
        hour,
        minute,
        second,
        tz,
    })
}

/// The `xsd:dayTimeDuration` form of a timezone lexical, per SPARQL `TIMEZONE`
/// (`Z`/empty → `PT0S`, `+01:00` → `PT1H`, `-05:30` → `-PT5H30M`).
pub(super) fn tz_to_duration(tz: &str) -> String {
    if tz.is_empty() || tz == "Z" {
        return "PT0S".to_string();
    }
    let (sign, rest) = match tz.strip_prefix('+') {
        Some(r) => ("", r),
        None => match tz.strip_prefix('-') {
            Some(r) => ("-", r),
            None => return "PT0S".to_string(),
        },
    };
    let mut it = rest.split(':');
    let h: i64 = it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
    let m: i64 = it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
    let mut out = format!("{sign}PT");
    if h != 0 {
        out.push_str(&format!("{h}H"));
    }
    if m != 0 {
        out.push_str(&format!("{m}M"));
    }
    if h == 0 && m == 0 {
        out.push_str("0S");
    }
    out
}

/// The current UTC instant as an `xsd:dateTime` lexical (`NOW()`), without a date crate:
/// seconds-since-epoch → civil date via Howard Hinnant's `days_from_civil` inverse.
pub(super) fn now_xsd_datetime() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    let (hh, mm, ss) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    format!("{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}Z")
}

/// Civil (proleptic Gregorian) `(year, month, day)` from a days-since-1970-01-01 count.
pub(super) fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32; // [1, 31]
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32; // [1, 12]
    (if m <= 2 { y + 1 } else { y }, m, d)
}

// ── MEDULLA-130 helpers: RDF-star quoted-triple term ──

/// Whether a binding is a quoted-triple term.
pub(super) fn is_quoted(b: &Binding) -> bool {
    b.is_triple()
}

/// Project component `idx` (0=subject, 1=predicate, 2=object) of a quoted-triple term.
pub(super) fn quoted_component(b: &Binding, idx: usize) -> Option<Binding> {
    match b {
        Binding::Triple(parts) => parts.get(idx).cloned(),
        _ => None,
    }
}

#[cfg(test)]
pub(super) fn view_of_turtle(ttl: &str) -> GraphView {
    let core = medulla_graph_core::graph::GraphCore::new();
    let mut iris = crate::mapping::IriStore::default();
    crate::mapping::load_triples(
        &core,
        &mut iris,
        "g",
        crate::mapping::parse_turtle(ttl).unwrap(),
    )
    .unwrap();
    core.analysis_snapshot()
}

// ── MEDULLA-TYPED-PACKS-R108.16: the ranked catalog function ────────────────────────────

/// The `GraphView` key of the node a bound asset term names.
fn catalog_node_key(ctx: &Ctx, asset: &Binding) -> Option<String> {
    let bare = match asset {
        Binding::Iri(iri) => iri.clone(),
        _ => return None,
    };
    asset
        .node_keys()
        .into_iter()
        .chain(
            ctx.proj
                .base_iri
                .as_ref()
                .and_then(|base| bare.strip_prefix(base.as_str()).map(str::to_string)),
        )
        .find(|key| source::node_row(ctx, key).is_some())
}

fn node_object(ctx: &Ctx, key: &str) -> Option<serde_json::Map<String, serde_json::Value>> {
    let blob = source::node_row(ctx, key)?;
    match medulla_types::msgpack::decode_property_value(blob.as_slice()).ok()? {
        serde_json::Value::Object(map) => Some(map),
        _ => None,
    }
}

/// The local name of a class or property term.
fn local_name(term: &str) -> &str {
    let bare = term.trim_start_matches('<').trim_end_matches('>');
    bare.rsplit(['#', '/']).next().unwrap_or(bare)
}

/// The glossary terms that define each asset of a graph, and the classes each term names.
#[derive(Default)]
pub(super) struct Definitions {
    terms: std::collections::HashMap<String, Vec<String>>,
    classes: std::collections::HashMap<String, Vec<String>>,
}

impl Definitions {
    /// Those of the active graph, read once for each query.
    fn of(ctx: &Ctx) -> Option<std::rc::Rc<Self>> {
        let key = flow::graph_key(ctx);
        if let Some(known) = ctx.existing.definitions.borrow().get(&key) {
            return Some(std::rc::Rc::clone(known));
        }
        let share = ctx.budget.share("the definitions of assets");
        let mut found = Self::default();
        let read = source::in_all_parts(ctx, None, |part| {
            let index = TripleIndex::of(part);
            for (relation, edges) in index.edges() {
                let (into, by_target) = match local_name(relation) {
                    "definesAsset" => (&mut found.terms, true),
                    "definesClass" => (&mut found.classes, false),
                    _ => continue,
                };
                for edge in edges {
                    let (from, to) = (index.id(edge.subject), index.id(edge.object));
                    let (key, value) = if by_target { (to, from) } else { (from, to) };
                    share.hold(2 * std::mem::size_of::<String>() + from.len() + to.len())?;
                    let values = into.entry(key.to_string()).or_default();
                    values.push(value.to_string());
                }
            }
            Ok(())
        });
        if let Err(refusal) = read {
            ctx.refuse(refusal);
            return None;
        }
        share.until_the_end();
        let found = std::rc::Rc::new(found);
        let mut kept = ctx.existing.definitions.borrow_mut();
        kept.insert(key, std::rc::Rc::clone(&found));
        Some(found)
    }
}

/// The ranking document of the node `key`: its own text, counters and flags, the labels of the
/// glossary terms that define it and the classes those terms name.
fn node_doc(
    ctx: &Ctx,
    key: &str,
) -> Option<medulla_catalog_source_types::catalog_relevance::AssetDoc> {
    use {
        medulla_catalog_source_types::catalog_relevance::term_labels,
        medulla_catalog_source_types::catalog_relevance::AssetDoc,
    };
    let mut doc = AssetDoc::from_props(&node_object(ctx, key)?);
    if let Some(index) = &ctx.proj.usage {
        doc.usage_reads =
            medulla_catalog_source_types::catalog_relevance::usage_of(index, &doc.names, key);
    }
    let definitions = Definitions::of(ctx)?;
    for term in definitions.terms.get(key).into_iter().flatten() {
        if let Some(term) = node_object(ctx, term) {
            doc.term_labels.extend(term_labels(&term));
        }
        let classes = definitions.classes.get(term).into_iter().flatten();
        doc.concepts
            .extend(classes.map(|class| local_name(class).to_string()));
    }
    Some(doc)
}

/// The ranking document of the asset a binding names. An article's described assets come from
/// its stored `cat:describedBest` value, the same one the SQL function reads
/// (MEDULLA-TYPED-PACKS-R108.16).
fn catalog_doc(
    ctx: &Ctx,
    asset: &Binding,
) -> Option<medulla_catalog_source_types::catalog_relevance::AssetDoc> {
    let key = catalog_node_key(ctx, asset)?;
    node_doc(ctx, &key)
}

/// `cat:relevance(?asset, "text")` and `cat:rankComponents(?asset, "text")`. A text over the
/// knob or blank ends the query with its coded refusal; an unbound or unknown asset is an
/// expression error, so its row fails safe.
pub(super) fn eval_catalog_function(
    ctx: &Ctx,
    iri: &str,
    args: &[Expression],
    sol: &Solution,
) -> Option<Binding> {
    use medulla_catalog_source_types::catalog_relevance as cr;
    let text = expr_str(ctx, args.get(1)?, sol)?;
    let text = match cr::validate_query(&text) {
        Ok(text) => text.to_string(),
        Err(coded) => {
            ctx.refuse(coded);
            return None;
        }
    };
    let asset = eval_term(ctx, args.first()?, sol)?;
    let doc = catalog_doc(ctx, &asset)?;
    if iri == cr::CAT_RANK_COMPONENTS_IRI {
        let c = cr::rank_components(&doc, &text);
        let multiplier = cr::trust_multiplier(&doc.flags);
        return Some(Binding::string(
            serde_json::json!({
                "text": c.text, "vector": c.vector, "usage": c.usage,
                "described_asset": cr::described_asset_component(&doc, &text),
                "trust": multiplier, "score": cr::relevance(&doc, &text),
            })
            .to_string(),
        ));
    }
    Some(Binding::double(cr::relevance(&doc, &text)))
}
