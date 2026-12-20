use super::*;

pub(super) fn eval_filter(ctx: &Ctx, expr: &Expression, sol: &Solution) -> bool {
    eval_expr_bool(ctx, expr, sol).unwrap_or(false)
}

// Rich FILTER expression evaluation (CONCEPT:MEDULLA-KG.ontology.rich-filter). The evaluator has three layers:
//   * `eval_term`     — evaluates ANY expression to a typed term `Binding` (Node vs
//                       Literal), preserving the type info `isIRI`/`STR`/`DATATYPE` need.
//   * `eval_expr_bool`— the boolean (FILTER) layer: logical ops, comparisons, `IN`,
//                       `IF`, `COALESCE`, and the boolean built-in `FunctionCall`s.
//   * `expr_str`/`num`— scalar projections over `eval_term`, used by BIND/aggregates.
// Datatype-aware where feasible (numeric comparison/equality); unsupported forms still
// fail SAFE (the FILTER yields `false` / the bind yields no value).

pub(super) fn eval_expr_bool(ctx: &Ctx, expr: &Expression, sol: &Solution) -> Option<bool> {
    match expr {
        Expression::Bound(v) => Some(sol.contains_key(v.as_str())),
        Expression::Equal(..)
        | Expression::SameTerm(..)
        | Expression::Greater(..)
        | Expression::GreaterOrEqual(..)
        | Expression::Less(..)
        | Expression::LessOrEqual(..) => eval_expr_bool_compare(ctx, expr, sol),
        Expression::And(..) | Expression::Or(..) | Expression::Not(..) => {
            eval_expr_bool_logic(ctx, expr, sol)
        }
        // `IN` (and `NOT IN`, which spargebra parses to `Not(In(…))`) — numeric-aware
        // membership over the candidate list.
        Expression::In(a, list) => eval_expr_bool_in(ctx, a, list, sol),
        Expression::If(c, t, e) => eval_expr_bool_if(ctx, c, t, e, sol),
        Expression::Coalesce(args) => args.iter().find_map(|e| eval_expr_bool(ctx, e, sol)),
        Expression::FunctionCall(f, args) => eval_bool_function(ctx, f, args, sol),
        // FILTER EXISTS / NOT EXISTS (CONCEPT:MEDULLA-KG.ontology.order-by-values-exists). `NOT EXISTS` parses to
        // `Not(Exists(…))`, so the negation is handled by the `Not` arm above. Evaluate
        // the sub-pattern under the active context and report whether ANY of its solutions
        // is COMPATIBLE with the current solution (agrees on the shared variables) — the
        // substitution-and-nonempty semantics of EXISTS.
        Expression::Exists(pattern) => eval_expr_bool_exists(ctx, pattern, sol),
        // Effective boolean value of any other value-producing expression.
        _ => eval_term(ctx, expr, sol).and_then(|b| ebv(&b)),
    }
}

/// The comparison arms of [`eval_expr_bool`]: `=`, `sameTerm`, and the ordering
/// operators.
pub(super) fn eval_expr_bool_compare(ctx: &Ctx, expr: &Expression, sol: &Solution) -> Option<bool> {
    match expr {
        Expression::Equal(a, b) => Some(terms_equal(ctx, a, b, sol)),
        Expression::SameTerm(a, b) => Some(eval_term(ctx, a, sol)? == eval_term(ctx, b, sol)?),
        Expression::Greater(a, b) => Some(compare_terms(ctx, a, b, sol)?.is_gt()),
        Expression::GreaterOrEqual(a, b) => Some(compare_terms(ctx, a, b, sol)?.is_ge()),
        Expression::Less(a, b) => Some(compare_terms(ctx, a, b, sol)?.is_lt()),
        Expression::LessOrEqual(a, b) => Some(compare_terms(ctx, a, b, sol)?.is_le()),
        _ => unreachable!("eval_expr_bool_compare called with a non-comparison Expression variant"),
    }
}

/// The boolean-connective arms of [`eval_expr_bool`]: `&&`, `||`, `!`.
pub(super) fn eval_expr_bool_logic(ctx: &Ctx, expr: &Expression, sol: &Solution) -> Option<bool> {
    match expr {
        Expression::And(a, b) => Some(eval_expr_bool(ctx, a, sol)? && eval_expr_bool(ctx, b, sol)?),
        Expression::Or(a, b) => Some(eval_expr_bool(ctx, a, sol)? || eval_expr_bool(ctx, b, sol)?),
        Expression::Not(a) => Some(!eval_expr_bool(ctx, a, sol)?),
        _ => unreachable!("eval_expr_bool_logic called with a non-logic Expression variant"),
    }
}

/// The `IN` arm of [`eval_expr_bool`]: numeric-aware membership over the candidate list.
pub(super) fn eval_expr_bool_in(
    ctx: &Ctx,
    a: &Expression,
    list: &[Expression],
    sol: &Solution,
) -> Option<bool> {
    let lhs = eval_term(ctx, a, sol)?;
    Some(list.iter().any(|e| {
        eval_term(ctx, e, sol)
            .map(|rhs| term_equal(&lhs, &rhs))
            .unwrap_or(false)
    }))
}

/// The `IF` arm of [`eval_expr_bool`].
pub(super) fn eval_expr_bool_if(
    ctx: &Ctx,
    c: &Expression,
    t: &Expression,
    e: &Expression,
    sol: &Solution,
) -> Option<bool> {
    if eval_expr_bool(ctx, c, sol).unwrap_or(false) {
        eval_expr_bool(ctx, t, sol)
    } else {
        eval_expr_bool(ctx, e, sol)
    }
}

/// The `EXISTS` arm of [`eval_expr_bool`]: whether any solution of the sub-pattern is
/// COMPATIBLE with the current solution (agrees on the shared variables) — the
/// substitution-and-nonempty semantics of EXISTS.
pub(super) fn eval_expr_bool_exists(
    ctx: &Ctx,
    pattern: &GraphPattern,
    sol: &Solution,
) -> Option<bool> {
    let sols = eval_pattern(ctx, pattern).ok()?;
    Some(sols.iter().any(|s| merge(sol, s).is_some()))
}

/// Evaluate any expression to a typed term `Binding` (CONCEPT:MEDULLA-KG.ontology.rich-filter). Preserves the
/// Node/Literal distinction so `isIRI`/`isLiteral`/`STR`/`DATATYPE` resolve correctly.
pub(super) fn eval_term(ctx: &Ctx, e: &Expression, sol: &Solution) -> Option<Binding> {
    match e {
        Expression::Variable(v) => sol.get(v.as_str()).cloned(),
        Expression::Literal(l) => Some(Binding::from_query_literal(l)),
        Expression::NamedNode(n) => Some(Binding::iri(n.as_str())),
        Expression::Add(..)
        | Expression::Subtract(..)
        | Expression::Multiply(..)
        | Expression::Divide(..)
        | Expression::UnaryPlus(..)
        | Expression::UnaryMinus(..) => eval_term_arith(ctx, e, sol),
        Expression::If(c, t, f) => eval_term_if(ctx, c, t, f, sol),
        Expression::Coalesce(args) => args.iter().find_map(|a| eval_term(ctx, a, sol)),
        Expression::FunctionCall(f, args) => eval_str_function(ctx, f, args, sol),
        // Boolean-valued expressions render as an xsd:boolean lexical — including
        // `EXISTS` used in a value context, e.g. `BIND(EXISTS { … } AS ?x)` (CONCEPT:MEDULLA-KG.ontology.order-by-values-exists).
        Expression::Bound(_)
        | Expression::Equal(..)
        | Expression::SameTerm(..)
        | Expression::Greater(..)
        | Expression::GreaterOrEqual(..)
        | Expression::Less(..)
        | Expression::LessOrEqual(..)
        | Expression::And(..)
        | Expression::Or(..)
        | Expression::Not(..)
        | Expression::In(..)
        | Expression::Exists(_) => eval_term_bool_literal(ctx, e, sol),
    }
}

/// The arithmetic arms of [`eval_term`]: `+`, `-`, `*`, `/`, unary `+`/`-`. The result type
/// follows the numeric tower; `/` by zero is `None` (undefined), not a panic or an infinity.
pub(super) fn eval_term_arith(ctx: &Ctx, e: &Expression, sol: &Solution) -> Option<Binding> {
    let binary = |a: &Expression, b: &Expression, op: ArithOp| {
        let (x, y) = (num_value(ctx, a, sol)?, num_value(ctx, b, sol)?);
        Some(x.arith(op, y)?.into_binding())
    };
    match e {
        Expression::Add(a, b) => binary(a, b, ArithOp::Add),
        Expression::Subtract(a, b) => binary(a, b, ArithOp::Sub),
        Expression::Multiply(a, b) => binary(a, b, ArithOp::Mul),
        Expression::Divide(a, b) => binary(a, b, ArithOp::Div),
        Expression::UnaryPlus(a) => Some(num_value(ctx, a, sol)?.into_binding()),
        Expression::UnaryMinus(a) => {
            let n = num_value(ctx, a, sol)?;
            Some(n.with_value(-n.as_f64()).into_binding())
        }
        _ => unreachable!("eval_term_arith called with a non-arithmetic Expression variant"),
    }
}

/// The `IF` arm of [`eval_term`].
pub(super) fn eval_term_if(
    ctx: &Ctx,
    c: &Expression,
    t: &Expression,
    f: &Expression,
    sol: &Solution,
) -> Option<Binding> {
    if eval_expr_bool(ctx, c, sol).unwrap_or(false) {
        eval_term(ctx, t, sol)
    } else {
        eval_term(ctx, f, sol)
    }
}

/// The boolean-valued-expression arm of [`eval_term`]: render as an xsd:boolean lexical.
pub(super) fn eval_term_bool_literal(ctx: &Ctx, e: &Expression, sol: &Solution) -> Option<Binding> {
    Some(Binding::boolean(eval_expr_bool(ctx, e, sol)?))
}

/// Boolean SPARQL built-ins (CONCEPT:MEDULLA-KG.ontology.rich-filter): `REGEX`, `CONTAINS`/`STRSTARTS`/`STRENDS`,
/// `LANGMATCHES`, and the `isIRI`/`isBlank`/`isLiteral`/`isNumeric` type tests.
///
/// `Function` has far more variants than the boolean built-ins, so this dispatch
/// ends in a catch-all by nature. The four unary term-type tests are looked up with
/// `bool_builtins::term_type_test` from that catch-all; every other variant yields `None`.
pub(super) fn eval_bool_function(
    ctx: &Ctx,
    f: &Function,
    args: &[Expression],
    sol: &Solution,
) -> Option<bool> {
    use spargebra::algebra::Function as F;
    match f {
        F::Contains => eval_bool_str_relation(ctx, args, sol, |text, part| text.contains(part)),
        F::StrStarts => eval_bool_str_relation(ctx, args, sol, |text, part| text.starts_with(part)),
        F::StrEnds => eval_bool_str_relation(ctx, args, sol, |text, part| text.ends_with(part)),
        F::LangMatches => eval_bool_langmatches(ctx, args, sol),
        F::Regex => eval_bool_regex(ctx, args, sol),
        // RDF-star (CONCEPT:MEDULLA-KG.ontology.concept-5): isTRIPLE tests whether the term is a quoted triple.
        F::IsTriple => Some(term_test(ctx, args.first()?, sol, is_quoted)),
        // GeoSPARQL boolean spatial relations (CONCEPT:MEDULLA-KG.ontology.concept-10): a `geof:sf*` call parses
        // to `Function::Custom(<geof-ns>…)`; we evaluate the two operands to their WKT
        // lexical forms and lower the relation onto medulla-geo's DE-9IM predicates.
        #[cfg(feature = "geosparql")]
        F::Custom(iri)
            if iri
                .as_str()
                .starts_with(medulla_rdf_geosparql::geosparql::GEOF_NS) =>
        {
            eval_bool_geof(ctx, iri.as_str(), args, sol)
        }
        _ => {
            let test = term_type_test(f)?;
            Some(term_test(ctx, args.first()?, sol, test))
        }
    }
}

/// `LANGMATCHES(?lang, range)`: case-insensitive BCP-47 range match (`*`, exact, or a
/// `range-` prefix).
pub(super) fn eval_bool_langmatches(
    ctx: &Ctx,
    args: &[Expression],
    sol: &Solution,
) -> Option<bool> {
    let tag = string_arg(ctx, args.first()?, sol)?.to_lowercase();
    let range = string_arg(ctx, args.get(1)?, sol)?.to_lowercase();
    Some((range == "*" && !tag.is_empty()) || tag == range || tag.starts_with(&format!("{range}-")))
}

/// `REGEX(text, pattern, flags?)`: `i` in `flags` enables case-insensitive matching.
pub(super) fn eval_bool_regex(ctx: &Ctx, args: &[Expression], sol: &Solution) -> Option<bool> {
    let text = string_arg(ctx, args.first()?, sol)?;
    let pat = string_arg(ctx, args.get(1)?, sol)?;
    let flags = match args.get(2) {
        Some(flags) => string_arg(ctx, flags, sol)?,
        None => String::new(),
    };
    let pattern = if flags.contains('i') {
        format!("(?i){pat}")
    } else {
        pat
    };
    regex::Regex::new(&pattern)
        .ok()
        .map(|re| re.is_match(&text))
}

/// Evaluate `arg` to a term and apply `test`; an unevaluable term is `false` (the
/// shared shape of the `isIRI`/`isBlank`/`isLiteral`/`isNumeric`/`isTRIPLE` tests).
pub(super) fn term_test(
    ctx: &Ctx,
    arg: &Expression,
    sol: &Solution,
    test: impl FnOnce(&Binding) -> bool,
) -> bool {
    eval_term(ctx, arg, sol).map(|b| test(&b)).unwrap_or(false)
}

/// A `geof:sf*` boolean spatial relation call: evaluate the two operands to their WKT
/// lexical forms and lower the relation onto medulla-geo's DE-9IM predicates.
#[cfg(feature = "geosparql")]
pub(super) fn eval_bool_geof(
    ctx: &Ctx,
    iri: &str,
    args: &[Expression],
    sol: &Solution,
) -> Option<bool> {
    let local = &iri[medulla_rdf_geosparql::geosparql::GEOF_NS.len()..];
    let a = expr_str(ctx, args.first()?, sol)?;
    let b = expr_str(ctx, args.get(1)?, sol)?;
    match medulla_rdf_geosparql::geosparql::eval_relation_checked(local, &a, &b) {
        Ok(verdict) => verdict,
        Err(refusal) => {
            ctx.refuse(refusal.to_coded());
            None
        }
    }
}

/// String/term-valued SPARQL built-ins (CONCEPT:MEDULLA-KG.ontology.rich-filter): `STR`/`IRI`/`LANG`/`DATATYPE`,
/// `UCASE`/`LCASE`/`STRLEN`/`CONCAT`/`SUBSTR`, plus the boolean built-ins rendered as an
/// xsd:boolean lexical so they compose inside other string expressions.
pub(super) fn eval_str_function(
    ctx: &Ctx,
    f: &Function,
    args: &[Expression],
    sol: &Solution,
) -> Option<Binding> {
    use spargebra::algebra::Function as F;
    match f {
        F::Str
        | F::Iri
        | F::Lang
        | F::Datatype
        | F::UCase
        | F::LCase
        | F::StrLen
        | F::Concat
        | F::SubStr => eval_str_core(ctx, f, args, sol),
        F::BNode | F::StrDt | F::StrLang | F::Uuid | F::StrUuid => {
            eval_str_term_ctors(ctx, f, args, sol)
        }
        // Pure-Rust RustCrypto, gated behind `sparql-hash` (OUT of pi). When the
        // feature is off they fall through to `_ => None` (unsupported, fails SAFE).
        #[cfg(feature = "sparql-hash")]
        F::Md5 | F::Sha1 | F::Sha256 | F::Sha384 | F::Sha512 => eval_str_hash(ctx, f, args, sol),
        F::Abs | F::Ceil | F::Floor | F::Round | F::Rand => eval_str_numeric(ctx, f, args, sol),
        F::Now
        | F::Year
        | F::Month
        | F::Day
        | F::Hours
        | F::Minutes
        | F::Seconds
        | F::Tz
        | F::Timezone => eval_str_datetime(ctx, f, args, sol),
        F::StrBefore | F::StrAfter | F::Replace | F::EncodeForUri => {
            eval_str_extras(ctx, f, args, sol)
        }
        // RDF-star / SPARQL-star term accessors (CONCEPT:MEDULLA-KG.ontology.concept-5): a quoted triple is a
        // first-class `Binding::Triple` term; TRIPLE constructs it and SUBJECT/PREDICATE/OBJECT project its
        // components.
        F::Triple | F::Subject | F::Predicate | F::Object | F::IsTriple => {
            eval_str_rdfstar(ctx, f, args, sol)
        }
        // Boolean built-ins composed in a string context → "true"/"false".
        F::Contains
        | F::StrStarts
        | F::StrEnds
        | F::Regex
        | F::LangMatches
        | F::IsIri
        | F::IsBlank
        | F::IsLiteral
        | F::IsNumeric => eval_str_bool_literal(ctx, f, args, sol),
        // The ranked catalog function (MEDULLA-TYPED-PACKS-R108.16).
        F::Custom(iri)
            if iri.as_str()
                == medulla_catalog_source_types::catalog_relevance::CAT_RELEVANCE_IRI
                || iri.as_str()
                    == medulla_catalog_source_types::catalog_relevance::CAT_RANK_COMPONENTS_IRI =>
        {
            eval_catalog_function(ctx, iri.as_str(), args, sol)
        }
        // GeoSPARQL value functions (CONCEPT:MEDULLA-KG.ontology.concept-10): `geof:distance(a,b,units)` → a
        // numeric literal; `geof:buffer(g,radius,units)` → a WKT lexical (a wktLiteral).
        // A boolean `geof:sf*` used in a value context renders as "true"/"false".
        #[cfg(feature = "geosparql")]
        F::Custom(iri)
            if iri
                .as_str()
                .starts_with(medulla_rdf_geosparql::geosparql::GEOF_NS) =>
        {
            eval_str_geof(ctx, f, iri.as_str(), args, sol)
        }
        _ => None,
    }
}

/// `STR`/`IRI`/`LANG`/`DATATYPE`/`UCASE`/`LCASE`/`STRLEN`/`CONCAT`/`SUBSTR`.
pub(super) fn eval_str_core(
    ctx: &Ctx,
    f: &Function,
    args: &[Expression],
    sol: &Solution,
) -> Option<Binding> {
    use spargebra::algebra::Function as F;
    match f {
        F::Str => Some(Binding::string(
            eval_term(ctx, args.first()?, sol)?.str_value()?,
        )),
        // `IRI`/`URI` (MEDULLA-FEDERATED-QUERY-R742.1): an IRI stays as it is, an absolute
        // string becomes that IRI, and a relative reference resolves against the query
        // `BASE` by RFC 3986. A relative reference with no `BASE` is an error value.
        F::Iri => {
            let arg = eval_term(ctx, args.first()?, sol)?;
            if arg.is_iri() {
                return Some(arg);
            }
            let text = arg.string_value()?.to_string();
            let iri = if has_iri_scheme(&text) {
                text
            } else {
                ctx.env.resolve(&text)?
            };
            Some(Binding::iri(iri))
        }
        // `LANG` is the language tag of a literal, and the empty string for any other
        // literal (SPARQL 1.1 section 17.4.2.6); a non-literal is an error value.
        F::Lang => {
            let arg = eval_term(ctx, args.first()?, sol)?;
            let literal = arg.as_literal()?;
            Some(Binding::string(
                literal.language.clone().unwrap_or_default(),
            ))
        }
        // `DATATYPE` is the datatype IRI of a literal: `xsd:string` for a plain one and
        // `rdf:langString` for a language-tagged one (section 17.4.2.7).
        F::Datatype => {
            let arg = eval_term(ctx, args.first()?, sol)?;
            Some(Binding::iri(arg.as_literal()?.datatype.clone()))
        }
        F::UCase => {
            let arg = eval_term(ctx, args.first()?, sol)?;
            Some(same_kind(&arg, arg.string_value()?.to_uppercase()))
        }
        F::LCase => {
            let arg = eval_term(ctx, args.first()?, sol)?;
            Some(same_kind(&arg, arg.string_value()?.to_lowercase()))
        }
        F::StrLen => Some(Binding::integer(
            string_arg(ctx, args.first()?, sol)?.chars().count() as i64,
        )),
        F::Concat => eval_str_concat(ctx, args, sol),
        F::SubStr => eval_str_substr(ctx, args, sol),
        _ => unreachable!("eval_str_core called with an out-of-group Function variant"),
    }
}

/// A string result of the same kind as `arg`: language-tagged when `arg` is, else plain.
pub(super) fn same_kind(arg: &Binding, text: String) -> Binding {
    match arg.as_literal().and_then(|l| l.language.as_deref()) {
        Some(tag) => Binding::lang(text, tag),
        None => Binding::string(text),
    }
}

/// `CONCAT(...)`: string-concatenate every argument. The result carries a language tag only
/// when every argument carries that same tag.
pub(super) fn eval_str_concat(ctx: &Ctx, args: &[Expression], sol: &Solution) -> Option<Binding> {
    let mut s = String::new();
    let mut tags: Vec<Option<String>> = Vec::new();
    for a in args {
        let term = eval_term(ctx, a, sol)?;
        s.push_str(term.string_value()?);
        tags.push(term.as_literal()?.language.clone());
    }
    let shared = tags
        .first()
        .cloned()
        .flatten()
        .filter(|tag| tags.iter().all(|t| t.as_deref() == Some(tag.as_str())));
    Some(match shared {
        Some(tag) => Binding::lang(s, &tag),
        None => Binding::string(s),
    })
}

/// `SUBSTR(str, start, len?)`: the characters at the 1-based positions `p` with
/// `round(start) <= p < round(start) + round(len)` (XPath `fn:substring`, which SPARQL 1.1
/// section 17.4.3.3 follows). A start before 1 shortens the result instead of clamping it, so
/// `SUBSTR("abcdef", 0, 3)` is `"ab"`; a missing length reads to the end.
pub(super) fn eval_str_substr(ctx: &Ctx, args: &[Expression], sol: &Solution) -> Option<Binding> {
    let source = eval_term(ctx, args.first()?, sol)?;
    let text = source.string_value()?.to_string();
    let round = |value: f64| (value + 0.5).floor();
    let start = round(num(ctx, args.get(1)?, sol)?);
    let end = match args.get(2) {
        Some(len) => start + round(num(ctx, len, sol)?),
        None => f64::INFINITY,
    };
    if start.is_nan() || end.is_nan() {
        return Some(same_kind(&source, String::new()));
    }
    let slice: String = text
        .chars()
        .enumerate()
        .filter(|(index, _)| {
            let position = (*index + 1) as f64;
            position >= start && position < end
        })
        .map(|(_, c)| c)
        .collect();
    Some(same_kind(&source, slice))
}

// ── Term constructors (CONCEPT:MEDULLA-KG.ontology.concept-4) ────────────────────────────────
/// BNODE() → a fresh blank node; BNODE(str) → a blank node labelled from the arg. The
/// arg-less form is NON-DETERMINISTIC (see `next_rand_u64`) and must stay out of any
/// cached/deterministic evaluation path.
///
/// STRDT(lexical, datatype) is the literal with that datatype, and STRLANG(lexical, tag) the
/// literal with that tag (SPARQL 1.1 sections 17.4.2.8 and 17.4.2.9). The lexical form must
/// be a simple literal, the datatype an IRI and the tag a non-empty string, else the result
/// is an error value.
///
/// UUID() → a fresh urn:uuid: IRI; STRUUID() → its lexical form. NON-DETERMINISTIC.
pub(super) fn eval_str_term_ctors(
    ctx: &Ctx,
    f: &Function,
    args: &[Expression],
    sol: &Solution,
) -> Option<Binding> {
    use spargebra::algebra::Function as F;
    match f {
        F::BNode => {
            let label = match args.first() {
                Some(a) => sanitize_bnode_label(&string_arg(ctx, a, sol)?),
                None => format!("b{:x}", fresh_id()),
            };
            Some(Binding::blank(label))
        }
        F::StrDt => {
            let lexical = simple_literal_arg(ctx, args.first()?, sol)?;
            match eval_term(ctx, args.get(1)?, sol)? {
                Binding::Iri(datatype) if datatype != RDF_LANG_STRING => {
                    Some(Binding::typed(lexical, datatype))
                }
                _ => None,
            }
        }
        F::StrLang => {
            let lexical = simple_literal_arg(ctx, args.first()?, sol)?;
            let tag = string_arg(ctx, args.get(1)?, sol)?;
            if tag.is_empty()
                || !tag
                    .split('-')
                    .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric()))
            {
                return None;
            }
            Some(Binding::lang(lexical, &tag))
        }
        F::Uuid => Some(Binding::iri(format!("urn:uuid:{}", fresh_uuid()))),
        F::StrUuid => Some(Binding::string(fresh_uuid())),
        _ => unreachable!("eval_str_term_ctors called with an out-of-group Function variant"),
    }
}

/// The lexical form of a simple (`xsd:string`, untagged) literal argument.
pub(super) fn simple_literal_arg(ctx: &Ctx, e: &Expression, sol: &Solution) -> Option<String> {
    match eval_term(ctx, e, sol)? {
        Binding::Literal(l) if l.datatype == XSD_STRING && l.language.is_none() => Some(l.lexical),
        _ => None,
    }
}

// ── Hash built-ins (CONCEPT:MEDULLA-KG.ontology.concept-4) ──────────────────────────────────
#[cfg(feature = "sparql-hash")]
pub(super) fn eval_str_hash(
    ctx: &Ctx,
    f: &Function,
    args: &[Expression],
    sol: &Solution,
) -> Option<Binding> {
    use spargebra::algebra::Function as F;
    let text = string_arg(ctx, args.first()?, sol)?;
    Some(Binding::string(match f {
        F::Md5 => hash_hex::<md5::Md5>(&text),
        F::Sha1 => hash_hex::<sha1::Sha1>(&text),
        F::Sha256 => hash_hex::<sha2::Sha256>(&text),
        F::Sha384 => hash_hex::<sha2::Sha384>(&text),
        F::Sha512 => hash_hex::<sha2::Sha512>(&text),
        _ => unreachable!("eval_str_hash called with an out-of-group Function variant"),
    }))
}

// ── Numeric built-ins (CONCEPT:MEDULLA-KG.ontology.concept-4) ───────────────────────────────
/// SPARQL ROUND is half-towards-positive-infinity (ROUND(-2.5)=-2, ROUND(2.5)=3). The result
/// keeps the numeric type of the argument. RAND() → xsd:double in [0,1). NON-DETERMINISTIC.
pub(super) fn eval_str_numeric(
    ctx: &Ctx,
    f: &Function,
    args: &[Expression],
    sol: &Solution,
) -> Option<Binding> {
    use spargebra::algebra::Function as F;
    if matches!(f, F::Rand) {
        return Some(Binding::double(rand_f64()));
    }
    let n = num_value(ctx, args.first()?, sol)?;
    let v = n.as_f64();
    let out = match f {
        F::Abs => v.abs(),
        F::Ceil => v.ceil(),
        F::Floor => v.floor(),
        F::Round => (v + 0.5).floor(),
        _ => unreachable!("eval_str_numeric called with an out-of-group Function variant"),
    };
    Some(n.with_value(out).into_binding())
}

// ── Date-time built-ins (CONCEPT:MEDULLA-KG.ontology.concept-4) ─────────────────────────────
/// NOW() → the current xsd:dateTime (UTC). NON-DETERMINISTIC.
pub(super) fn eval_str_datetime(
    ctx: &Ctx,
    f: &Function,
    args: &[Expression],
    sol: &Solution,
) -> Option<Binding> {
    use spargebra::algebra::Function as F;
    if matches!(f, F::Now) {
        return Some(Binding::typed(ctx.env.now.clone(), XSD_DATETIME));
    }
    let parts = parse_datetime(&expr_str(ctx, args.first()?, sol)?)?;
    Some(match f {
        F::Year => Binding::integer(parts.year),
        F::Month => Binding::integer(i64::from(parts.month)),
        F::Day => Binding::integer(i64::from(parts.day)),
        F::Hours => Binding::integer(i64::from(parts.hour)),
        F::Minutes => Binding::integer(i64::from(parts.minute)),
        F::Seconds => Binding::decimal(parts.second),
        F::Tz => Binding::string(parts.tz),
        F::Timezone => Binding::typed(
            tz_to_duration(&parts.tz),
            "http://www.w3.org/2001/XMLSchema#dayTimeDuration",
        ),
        _ => unreachable!("eval_str_datetime called with an out-of-group Function variant"),
    })
}

// ── String extras (CONCEPT:MEDULLA-KG.ontology.concept-4) ───────────────────────────────────
pub(super) fn eval_str_extras(
    ctx: &Ctx,
    f: &Function,
    args: &[Expression],
    sol: &Solution,
) -> Option<Binding> {
    use spargebra::algebra::Function as F;
    match f {
        F::StrBefore => {
            let source = eval_term(ctx, args.first()?, sol)?;
            let s = source.string_value()?;
            let sep = string_arg(ctx, args.get(1)?, sol)?;
            Some(match s.find(&sep) {
                Some(i) => same_kind(&source, s[..i].to_string()),
                None => Binding::string(String::new()),
            })
        }
        F::StrAfter => {
            let source = eval_term(ctx, args.first()?, sol)?;
            let s = source.string_value()?;
            let sep = string_arg(ctx, args.get(1)?, sol)?;
            Some(match s.find(&sep) {
                Some(i) => same_kind(&source, s[i + sep.len()..].to_string()),
                None => Binding::string(String::new()),
            })
        }
        // REPLACE(str, pattern, replacement [, flags]) — regex-backed (reuses the
        // `regex` dep already in `sparql`); `$1` back-references pass through. A pattern
        // that matches the empty string is an error value (SPARQL 1.1 section 17.4.3.15).
        F::Replace => {
            let source = eval_term(ctx, args.first()?, sol)?;
            let s = source.string_value()?.to_string();
            let pat = string_arg(ctx, args.get(1)?, sol)?;
            let rep = string_arg(ctx, args.get(2)?, sol)?;
            let flags = match args.get(3) {
                Some(flags) => string_arg(ctx, flags, sol)?,
                None => String::new(),
            };
            let pattern = if flags.contains('i') {
                format!("(?i){pat}")
            } else {
                pat
            };
            let re = regex::Regex::new(&pattern).ok()?;
            if re.is_match("") {
                return None;
            }
            Some(same_kind(
                &source,
                re.replace_all(&s, rep.as_str()).into_owned(),
            ))
        }
        F::EncodeForUri => Some(Binding::string(encode_for_uri(&string_arg(
            ctx,
            args.first()?,
            sol,
        )?))),
        _ => unreachable!("eval_str_extras called with an out-of-group Function variant"),
    }
}

// ── RDF-star / SPARQL-star term accessors (CONCEPT:MEDULLA-KG.ontology.concept-5) ────────────
pub(super) fn eval_str_rdfstar(
    ctx: &Ctx,
    f: &Function,
    args: &[Expression],
    sol: &Solution,
) -> Option<Binding> {
    use spargebra::algebra::Function as F;
    match f {
        F::Triple => {
            let s = eval_term(ctx, args.first()?, sol)?;
            let p = eval_term(ctx, args.get(1)?, sol)?;
            let o = eval_term(ctx, args.get(2)?, sol)?;
            Some(Binding::Triple(Box::new([s, p, o])))
        }
        F::Subject => quoted_component(&eval_term(ctx, args.first()?, sol)?, 0),
        F::Predicate => quoted_component(&eval_term(ctx, args.first()?, sol)?, 1),
        F::Object => quoted_component(&eval_term(ctx, args.first()?, sol)?, 2),
        F::IsTriple => Some(Binding::boolean(eval_bool_function(ctx, f, args, sol)?)),
        _ => unreachable!("eval_str_rdfstar called with an out-of-group Function variant"),
    }
}

/// Boolean built-ins composed in a value context → an `xsd:boolean` literal.
pub(super) fn eval_str_bool_literal(
    ctx: &Ctx,
    f: &Function,
    args: &[Expression],
    sol: &Solution,
) -> Option<Binding> {
    Some(Binding::boolean(eval_bool_function(ctx, f, args, sol)?))
}

/// GeoSPARQL value functions (CONCEPT:MEDULLA-KG.ontology.concept-10): `geof:distance(a,b,units)` → an
/// `xsd:double`; `geof:buffer(g,radius,units)` → a `geo:wktLiteral`. A boolean `geof:sf*`
/// used in a value context is an `xsd:boolean`.
#[cfg(feature = "geosparql")]
pub(super) fn eval_str_geof(
    ctx: &Ctx,
    f: &Function,
    iri: &str,
    args: &[Expression],
    sol: &Solution,
) -> Option<Binding> {
    let local = &iri[medulla_rdf_geosparql::geosparql::GEOF_NS.len()..];
    match local {
        "distance" => eval_str_geof_distance(ctx, args, sol),
        "buffer" => eval_str_geof_buffer(ctx, args, sol),
        "envelope" => Some(wkt_literal(
            medulla_rdf_geosparql::geosparql::eval_envelope(&expr_str(ctx, args.first()?, sol)?)?,
        )),
        _ => Some(Binding::boolean(eval_bool_function(ctx, f, args, sol)?)),
    }
}

/// A WKT geometry as a `geo:wktLiteral`.
#[cfg(feature = "geosparql")]
pub(super) fn wkt_literal(wkt: String) -> Binding {
    Binding::typed(wkt, "http://www.opengis.net/ont/geosparql#wktLiteral")
}

#[cfg(feature = "geosparql")]
pub(super) fn eval_str_geof_distance(
    ctx: &Ctx,
    args: &[Expression],
    sol: &Solution,
) -> Option<Binding> {
    let a = expr_str(ctx, args.first()?, sol)?;
    let b = expr_str(ctx, args.get(1)?, sol)?;
    let units = args
        .get(2)
        .and_then(|u| expr_str(ctx, u, sol))
        .unwrap_or_default();
    Some(Binding::double(
        medulla_rdf_geosparql::geosparql::eval_distance(&a, &b, &units)?,
    ))
}

#[cfg(feature = "geosparql")]
pub(super) fn eval_str_geof_buffer(
    ctx: &Ctx,
    args: &[Expression],
    sol: &Solution,
) -> Option<Binding> {
    let g = expr_str(ctx, args.first()?, sol)?;
    let radius = num(ctx, args.get(1)?, sol)?;
    let units = args
        .get(2)
        .and_then(|u| expr_str(ctx, u, sol))
        .unwrap_or_default();
    Some(wkt_literal(medulla_rdf_geosparql::geosparql::eval_buffer(
        &g, radius, &units,
    )?))
}

/// Datatype-aware `=` (CONCEPT:MEDULLA-KG.ontology.rich-filter): numerics compare by value, every other pair of
/// bound terms by term identity.
pub(super) fn terms_equal(ctx: &Ctx, a: &Expression, b: &Expression, sol: &Solution) -> bool {
    match (eval_term(ctx, a, sol), eval_term(ctx, b, sol)) {
        (Some(x), Some(y)) => term_equal(&x, &y),
        _ => false,
    }
}

/// The ordering of two expressions' values; `None` (an error value) when either is unbound
/// or the two are not comparable.
pub(super) fn compare_terms(
    ctx: &Ctx,
    a: &Expression,
    b: &Expression,
    sol: &Solution,
) -> Option<std::cmp::Ordering> {
    term_compare(&eval_term(ctx, a, sol)?, &eval_term(ctx, b, sol)?)
}

/// The lexical form of a string-like argument (a simple or language-tagged literal). An IRI,
/// a blank node or a typed non-string literal is not a string, so a string function applied
/// to one gives an error value (`None`), which a `FILTER` treats as false
/// (MEDULLA-FEDERATED-QUERY-R742.1).
pub(super) fn string_arg(ctx: &Ctx, e: &Expression, sol: &Solution) -> Option<String> {
    eval_term(ctx, e, sol)?.string_value().map(str::to_string)
}

/// Whether `text` starts with an RFC 3986 scheme (`ALPHA *( ALPHA / DIGIT / "+" / "-" / "." ) ":"`),
/// so it is an absolute IRI that needs no base.
fn has_iri_scheme(text: &str) -> bool {
    let Some((scheme, _)) = text.split_once(':') else {
        return false;
    };
    let mut chars = scheme.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// The lexical form of a literal argument of any datatype (a dateTime, a WKT literal, a
/// string); an IRI or blank node has none.
pub(super) fn expr_str(ctx: &Ctx, e: &Expression, sol: &Solution) -> Option<String> {
    eval_term(ctx, e, sol)?
        .as_literal()
        .map(|l| l.lexical.clone())
}

/// The numeric value of an expression, kept in its numeric type.
pub(super) fn num_value(ctx: &Ctx, e: &Expression, sol: &Solution) -> Option<Numeric> {
    eval_term(ctx, e, sol)?.numeric()
}

pub(super) fn num(ctx: &Ctx, e: &Expression, sol: &Solution) -> Option<f64> {
    num_value(ctx, e, sol).map(Numeric::as_f64)
}
