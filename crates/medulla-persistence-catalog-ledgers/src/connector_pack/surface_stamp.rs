//! The engine-stamped half of a connector-surface node (MEDULLA-TYPED-PACKS-R102.2,
//! R102.8).
//!
//! The engine stamps `cp:componentId`, `cp:entryRevision`, `cp:packDigest` and
//! `cp:lifecycle` on every surface node it projects; an author never writes
//! them. The projection writer and the `ShaclValidate` preflight share this one
//! stamping step, so what preflight validates is what projection stores.

use medulla_agent_types::agent_library::AgentLibraryLifecycle;
use medulla_catalog_types::connector_pack::{pack_component_id, PackEntryKind};
use medulla_rdf::oxrdf::{Literal, NamedNode, NamedOrBlankNode, Term, Triple};

use super::descriptor::{cp, CP, RDF_TYPE, XSD_INTEGER};
use super::projection::PackSurfaceMember;

/// The refusal code of an authored engine-stamped property.
pub const STAMPED_AUTHORED: &str = "CONTRACT_SHACL_VIOLATION";

/// The properties the engine stamps; an authored triple naming one is refused.
pub const STAMPED_PROPERTIES: [&str; 4] =
    ["componentId", "entryRevision", "packDigest", "lifecycle"];

/// The class the engine types each surface member with.
pub fn surface_class(kind: PackEntryKind) -> &'static str {
    match kind {
        PackEntryKind::Tool => "SurfaceTool",
        PackEntryKind::Prompt => "SurfacePrompt",
        PackEntryKind::Skill => "SurfaceSkill",
        _ => "Connector",
    }
}

/// The lifecycle literal a node carries.
pub fn lifecycle_label(lifecycle: AgentLibraryLifecycle) -> &'static str {
    match lifecycle {
        AgentLibraryLifecycle::Published => "active",
        AgentLibraryLifecycle::Retired => "retired",
        AgentLibraryLifecycle::Withdrawn => "withdrawn",
    }
}

/// The surface node of `member`.
pub fn node_of(member: &PackSurfaceMember) -> Result<NamedNode, String> {
    NamedNode::new(&member.uri).map_err(|error| {
        format!(
            "PACK_PROJECTION_SURFACE_IRI_INVALID: member '{}' is not an IRI: {error}",
            member.uri
        )
    })
}

fn stamp(subject: &NamedNode, predicate: &str, value: Literal) -> Triple {
    Triple::new(subject.clone(), cp(predicate), Term::from(value))
}

/// The triples the engine stamps on one member's node.
pub fn stamped(member: &PackSurfaceMember, digest: &str) -> Result<Vec<Triple>, String> {
    let node = node_of(member)?;
    let revision = Literal::new_typed_literal(
        member.entry_revision.to_string(),
        NamedNode::new_unchecked(XSD_INTEGER),
    );
    Ok(vec![
        Triple::new(
            node.clone(),
            NamedNode::new_unchecked(RDF_TYPE),
            Term::from(cp(surface_class(member.kind))),
        ),
        stamp(
            &node,
            "componentId",
            Literal::new_simple_literal(&member.component_id),
        ),
        stamp(&node, "entryRevision", revision),
        stamp(&node, "packDigest", Literal::new_simple_literal(digest)),
        stamp(
            &node,
            "lifecycle",
            Literal::new_simple_literal(lifecycle_label(member.lifecycle)),
        ),
    ])
}

/// The first authored triple that names an engine-stamped property, as the
/// refusal text; `None` when the author stamped nothing. A stamped property is
/// the engine's, so an author who sets one would forge identity.
pub fn authored_stamp_violation(triples: &[Triple]) -> Option<String> {
    triples.iter().find_map(|triple| {
        let local = triple.predicate.as_str().strip_prefix(CP)?;
        STAMPED_PROPERTIES.contains(&local).then(|| {
            format!(
                "{STAMPED_AUTHORED}: cp:{local} is stamped by the engine and is never authored (subject {})",
                triple.subject
            )
        })
    })
}

/// The kind a surface class names, or `None` for any other class.
fn kind_of(class: &str) -> Option<PackEntryKind> {
    match class.strip_prefix(CP)? {
        "SurfaceTool" => Some(PackEntryKind::Tool),
        "SurfacePrompt" => Some(PackEntryKind::Prompt),
        "SurfaceSkill" => Some(PackEntryKind::Skill),
        _ => None,
    }
}

/// The surface members an authored graph declares, as the projection would list
/// them for a first, published revision. The component id follows the id rule of
/// the pack (`pack_component_id`) for `tool://<connector>/<name>`; any other
/// member IRI keeps the IRI as its one id. The value is a preview: the shapes ask
/// for exactly one id, and the committed head names the real one.
pub fn preview_members(triples: &[Triple]) -> Vec<PackSurfaceMember> {
    let mut members = std::collections::BTreeMap::new();
    for triple in triples {
        let (NamedOrBlankNode::NamedNode(subject), Term::NamedNode(class)) =
            (&triple.subject, &triple.object)
        else {
            continue;
        };
        if triple.predicate.as_str() != RDF_TYPE {
            continue;
        }
        let Some(kind) = kind_of(class.as_str()) else {
            continue;
        };
        let uri = subject.as_str().to_string();
        let component_id = match uri
            .strip_prefix("tool://")
            .and_then(|rest| rest.split_once('/'))
        {
            Some((connector, name)) => pack_component_id(connector, kind, name),
            None => uri.clone(),
        };
        members.insert(
            uri.clone(),
            PackSurfaceMember {
                uri,
                kind,
                component_id,
                entry_revision: 1,
                lifecycle: AgentLibraryLifecycle::Published,
            },
        );
    }
    members.into_values().collect()
}

/// The authored graph with the engine's stamps added: what the projection would
/// store for it. Refuses a graph that authors a stamped property.
pub fn stamp_authored(triples: Vec<Triple>) -> Result<Vec<Triple>, String> {
    if let Some(refusal) = authored_stamp_violation(&triples) {
        return Err(refusal);
    }
    let mut out = triples;
    for member in preview_members(&out.clone()) {
        out.extend(stamped(&member, PREVIEW_DIGEST)?);
    }
    Ok(out)
}

/// The pack digest a preflight stamps: the shapes ask for a string, not a value.
pub const PREVIEW_DIGEST: &str = "preflight";

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(turtle: &str) -> Vec<Triple> {
        medulla_rdf::mapping::parse_turtle(turtle).expect("turtle parses")
    }

    const TOOL: &str = "@prefix cp: <https://knuckles-team.github.io/ontology/connector-pack#> .\n<tool://widget-mcp/list_widgets> a cp:SurfaceTool .\n";

    fn count(triples: &[Triple], local: &str) -> usize {
        triples
            .iter()
            .filter(|triple| triple.predicate == cp(local))
            .count()
    }

    // spec: MEDULLA-TYPED-PACKS-R102.8
    #[test]
    fn stamping_adds_exactly_one_of_each_stamped_property() {
        let stamped = stamp_authored(parse(TOOL)).expect("an unstamped tool stamps");
        for local in STAMPED_PROPERTIES {
            assert_eq!(count(&stamped, local), 1, "cp:{local}");
        }
    }

    // spec: MEDULLA-TYPED-PACKS-R102.8
    #[test]
    fn an_authored_component_id_is_refused() {
        let forged =
            format!("{TOOL}<tool://widget-mcp/list_widgets> cp:componentId \"forged\" .\n");
        let refusal = stamp_authored(parse(&forged)).expect_err("a forged id is refused");
        assert!(refusal.starts_with(STAMPED_AUTHORED), "{refusal}");
        assert!(refusal.contains("componentId"), "{refusal}");
    }

    // spec: MEDULLA-TYPED-PACKS-R102.8
    #[test]
    fn a_graph_without_surface_nodes_is_unchanged() {
        let plain = parse("<urn:a> <urn:b> <urn:c> .\n");
        assert_eq!(stamp_authored(plain.clone()).unwrap(), plain);
    }

    const SHAPES: &str =
        include_str!("../../../medulla-core/ontology/connector_pack-v1.shapes.ttl");

    const PREFIXES: &str = "@prefix cp: <https://knuckles-team.github.io/ontology/connector-pack#> .\n@prefix ex: <https://example.org/> .\n";

    fn conforms(triples: &[Triple]) -> bool {
        let document = medulla_rdf::mapping::to_ntriples(triples).expect("serializes");
        medulla_shacl::validate_turtle(SHAPES, &document)
            .expect("validation runs")
            .conforms
    }

    const LINKED: &str =
        "<tool://widget-mcp/list_widgets> a cp:SurfaceTool ; cp:operatesOn ex:Widget .\n";

    // spec: MEDULLA-TYPED-PACKS-R102.8
    #[test]
    fn an_authored_tool_without_a_component_id_passes_after_stamping() {
        let raw = parse(&format!("{PREFIXES}{LINKED}"));
        assert!(
            !conforms(&raw),
            "the shape is not vacuous: an unstamped SurfaceTool is refused"
        );
        let stamped = stamp_authored(raw).expect("stamping succeeds");
        assert!(conforms(&stamped), "the stamped form conforms");
    }

    // spec: MEDULLA-TYPED-PACKS-R102.8
    #[test]
    fn stamping_keeps_the_domain_link_constraint() {
        let no_link = parse(&format!(
            "{PREFIXES}<tool://widget-mcp/list_widgets> a cp:SurfaceTool .\n"
        ));
        let stamped = stamp_authored(no_link).expect("stamping succeeds");
        assert!(
            !conforms(&stamped),
            "a tool with no domain link is still refused"
        );
    }
}
