//! Bounded ConnectorPack archive and entry validation.

use std::collections::{BTreeMap, BTreeSet};

use medulla_catalog_types::{
    connector_pack::ConnectorPackImportRequest, connector_pack::PackEntry,
    connector_pack::PackEntryKind, connector_pack::PackProofJustification,
    connector_pack::PackViolation, connector_pack::PackViolationCode, connector_pack::PackWarning,
    connector_pack::PackWarningCode,
};
use medulla_method_contract::contract::Digest256;
use sha2::{Digest, Sha256};

#[cfg(feature = "rdf")]
use medulla_prover::proof_payload::{
    ProofPayload, PROOF_PAYLOAD_CLAIM, PROOF_PAYLOAD_CLASS, PROOF_PAYLOAD_DECLARATION,
    PROOF_PAYLOAD_FILE, PROOF_PAYLOAD_PROJECT_DIR, PROOF_PAYLOAD_STATEMENT,
    PROOF_PAYLOAD_THEOREM_DIGEST, PROOF_PAYLOAD_TOOLCHAIN_DIGEST,
};
#[cfg(feature = "rdf")]
use medulla_types::proof::CheckTarget;

use medulla_persistence_catalog_ledgers::connector_pack::decode_schema_mappings;
use medulla_persistence_catalog_ledgers::connector_pack::CONNECTOR_DECLARATION_URI;

use super::facts::uri_prefix;
use super::json::parse_bounded_json;
#[cfg(feature = "rdf")]
use crate::admin::connector_pack::admitted::admit;

#[cfg(feature = "rdf")]
pub mod core_classes;
#[cfg(feature = "rdf")]
pub mod surface;

pub fn validate_index(
    request: &ConnectorPackImportRequest,
    archive: &[u8],
    all: &[&PackEntry],
    violations: &mut Vec<PackViolation>,
    warnings: &mut Vec<PackWarning>,
    proof_justifications: &mut Vec<PackProofJustification>,
) -> Option<Digest256> {
    let mut validator = IndexValidator::new(
        request,
        archive,
        all,
        violations,
        warnings,
        proof_justifications,
    );
    validate_header(request, archive, validator.violations);
    check_duplicate_component_ids(request.index.connector.as_str(), all, validator.violations);
    for entry in all {
        validator.validate_entry(entry);
    }
    finish_validation(&mut validator);
    validator.object_model_shape_digest
}

/// MEDULLA-DECISION-ENGINE-R075.2: wire the standalone
/// `medulla_catalog_types::connector_pack::rapid_r075::check_unique_component_ids` into
/// this real pack-import entry point, over every entry's actual minted
/// component id (connector + kind + name), rather than leaving it exercised
/// only by its own module test.
fn check_duplicate_component_ids(
    connector: &str,
    all: &[&PackEntry],
    violations: &mut Vec<PackViolation>,
) {
    let ids: Vec<String> = all
        .iter()
        .map(|entry| {
            medulla_catalog_types::connector_pack::pack_component_id(
                connector,
                entry.kind,
                &entry.name,
            )
        })
        .collect();
    if medulla_catalog_types::connector_pack::rapid_r075::check_unique_component_ids(
        ids.iter().map(String::as_str),
    )
    .is_err()
    {
        violations.push(violation(
            PackViolationCode::DuplicateComponentId,
            None,
            "two entries mint the same component id",
        ));
    }
}

fn validate_header(
    request: &ConnectorPackImportRequest,
    archive: &[u8],
    violations: &mut Vec<PackViolation>,
) {
    if request.index.server.kind != PackEntryKind::McpServer
        || archive.len() as u64 != request.index.archive.length
    {
        violations.push(violation(
            PackViolationCode::MalformedIndex,
            None,
            "pack must name exactly one MCP server and the declared archive length",
        ));
    }
    if let Err(detail) = medulla_catalog_types::connector_pack::verify_pages(&request.index.pages) {
        violations.push(violation(PackViolationCode::MalformedIndex, None, &detail));
    }
    let listed: Vec<&PackEntry> = request.index.all_entries().collect();
    if listed.windows(2).any(|pair| pair[0].uri >= pair[1].uri) {
        violations.push(violation(
            PackViolationCode::MalformedIndex,
            None,
            "pack entries must be sorted by unique URI",
        ));
    }
    validate_catalog_binding(request, violations);
}

fn validate_catalog_binding(
    request: &ConnectorPackImportRequest,
    violations: &mut Vec<PackViolation>,
) {
    if request.index.catalog.catalog_generation == 0
        || request.index.catalog.child_connection_generation == 0
    {
        violations.push(violation(
            PackViolationCode::MalformedIndex,
            None,
            "catalog and child connection generations must be non-zero",
        ));
    }
}

struct IndexValidator<'a> {
    request: &'a ConnectorPackImportRequest,
    archive: &'a [u8],
    violations: &'a mut Vec<PackViolation>,
    warnings: &'a mut Vec<PackWarning>,
    uris: BTreeSet<String>,
    ids: BTreeSet<String>,
    ranges: Vec<(u64, u64)>,
    ontologies: Vec<String>,
    shapes: Vec<String>,
    ontology_iris: BTreeSet<&'a str>,
    shape_owners: BTreeMap<String, String>,
    /// Every Prompt entry's URI: what a blueprint's `extends` may name.
    prompt_uris: BTreeSet<String>,
    /// SHA-256 of the shapes compiled from the pack's object-model declarations
    /// (MEDULLA-TYPED-PACKS-R650.5); `None` when it declares none.
    object_model_shape_digest: Option<Digest256>,
    /// The proof payload individuals the pack's ontology entries declare
    /// (MEDULLA-LEAN-JUSTIFICATION-R005), each attributed to its entry's URI.
    #[cfg(feature = "rdf")]
    proof_payloads: Vec<(String, ProofPayload)>,
    /// The verified proof payloads the import records (MEDULLA-
    /// LEAN-JUSTIFICATION-R005); only digests that verified against the
    /// registered backend land here.
    proof_justifications: &'a mut Vec<PackProofJustification>,
}

impl<'a> IndexValidator<'a> {
    fn new(
        request: &'a ConnectorPackImportRequest,
        archive: &'a [u8],
        all: &[&'a PackEntry],
        violations: &'a mut Vec<PackViolation>,
        warnings: &'a mut Vec<PackWarning>,
        proof_justifications: &'a mut Vec<PackProofJustification>,
    ) -> Self {
        Self {
            request,
            archive,
            violations,
            warnings,
            uris: BTreeSet::new(),
            ids: BTreeSet::new(),
            ranges: Vec::new(),
            ontologies: Vec::new(),
            shapes: Vec::new(),
            ontology_iris: all
                .iter()
                .filter(|entry| entry.kind == PackEntryKind::Ontology)
                .map(|entry| entry.uri.as_str())
                .collect(),
            shape_owners: BTreeMap::new(),
            prompt_uris: all
                .iter()
                .filter(|entry| entry.kind == PackEntryKind::Prompt)
                .map(|entry| entry.uri.clone())
                .collect(),
            object_model_shape_digest: None,
            #[cfg(feature = "rdf")]
            proof_payloads: Vec::new(),
            proof_justifications,
        }
    }

    fn validate_entry(&mut self, entry: &PackEntry) {
        self.validate_identity(entry);
        self.validate_sections(entry);
        let body = section_bytes(self.archive, &entry.body).unwrap_or_default();
        self.validate_body(entry, body);
        self.validate_schemas(entry);
        self.validate_annotations(entry);
        if entry_description(entry, body).is_none() {
            self.warnings.push(PackWarning {
                code: PackWarningCode::EmptyDescription,
                uri: Some(entry.uri.clone()),
                detail: "entry description is empty".into(),
            });
        }
    }

    fn validate_identity(&mut self, entry: &PackEntry) {
        if !canonical_identity(entry) {
            self.reject(
                PackViolationCode::MalformedIndex,
                Some(&entry.uri),
                "entry URI and name must be non-empty canonical text",
            );
        }
        if !self.uris.insert(entry.uri.clone()) {
            self.reject(
                PackViolationCode::MalformedIndex,
                Some(&entry.uri),
                "entry URI is duplicated",
            );
        }
        validate_uri_kind(self, entry);
        let expected_server = format!("mcp-server://{}", self.request.index.connector.as_str());
        if entry.kind == PackEntryKind::McpServer && entry.uri != expected_server {
            self.reject(
                PackViolationCode::MalformedIndex,
                Some(&entry.uri),
                "server URI must name the pack connector exactly",
            );
        }
        let id = medulla_catalog_types::connector_pack::pack_component_id(
            self.request.index.connector.as_str(),
            entry.kind,
            &entry.name,
        );
        if !self.ids.insert(id) {
            self.reject(
                PackViolationCode::DuplicateComponentId,
                Some(&entry.uri),
                "two entries mint the same component id",
            );
        }
    }

    fn validate_sections(&mut self, entry: &PackEntry) {
        let sections = [(
            &entry.body,
            medulla_catalog_types::connector_pack::MAX_PACK_BODY_BYTES,
        )]
        .into_iter()
        .chain(entry.input_schema.iter().map(|section| {
            (
                section,
                medulla_catalog_types::connector_pack::MAX_PACK_SCHEMA_SECTION_BYTES,
            )
        }))
        .chain(entry.output_schema.iter().map(|section| {
            (
                section,
                medulla_catalog_types::connector_pack::MAX_PACK_SCHEMA_SECTION_BYTES,
            )
        }));
        for (section, limit) in sections {
            self.validate_section(entry, section, limit);
        }
    }

    fn validate_section(
        &mut self,
        entry: &PackEntry,
        section: &medulla_catalog_types::connector_pack::PackSection,
        limit: u64,
    ) {
        let Ok(bytes) = section_bytes(self.archive, section) else {
            self.reject(
                PackViolationCode::MalformedSections,
                Some(&entry.uri),
                "section is out of range or exceeds its bound",
            );
            return;
        };
        // An in-range section covers its bytes whatever else is wrong with it,
        // so an oversized section is reported as G2 alone, never also as a G4
        // coverage gap it did not cause. A schema may stand inside the body of its own entry,
        // which covers it (MEDULLA-TYPED-PACKS-R106.15).
        if std::ptr::eq(section, &entry.body) || !lies_within(section, &entry.body) {
            self.ranges.push((
                section.offset,
                section.offset.saturating_add(section.length),
            ));
        }
        if !section.chunks.is_empty() {
            self.validate_chunks(entry, section, limit);
            return;
        }
        if section.length > limit {
            self.reject(
                PackViolationCode::PackTooLarge,
                Some(&entry.uri),
                "section exceeds its served size bound",
            );
            return;
        }
        if Digest256::from_bytes(Sha256::digest(bytes).into()) != section.sha256 {
            self.reject(
                PackViolationCode::PackDigestMismatch,
                Some(&entry.uri),
                "section digest differs from archive bytes",
            );
        }
    }

    /// MEDULLA-TYPED-PACKS-R023.2: a chunked section is checked one chunk at a time. Each
    /// chunk is at most the bound of its kind and is hashed on its own; the section digest is
    /// the digest of the chunk digests in order, and the chunks cover the section exactly.
    fn validate_chunks(
        &mut self,
        entry: &PackEntry,
        section: &medulla_catalog_types::connector_pack::PackSection,
        limit: u64,
    ) {
        let total: u64 = section
            .chunks
            .iter()
            .try_fold(0u64, |sum, chunk| sum.checked_add(chunk.length))
            .unwrap_or(u64::MAX);
        if total != section.length || section.chunks.iter().any(|chunk| chunk.length == 0) {
            self.reject(
                PackViolationCode::MalformedSections,
                Some(&entry.uri),
                "section chunks do not cover the section exactly",
            );
            return;
        }
        if section.chunks.iter().any(|chunk| chunk.length > limit) {
            self.reject(
                PackViolationCode::PackTooLarge,
                Some(&entry.uri),
                "section chunk exceeds its served size bound",
            );
            return;
        }
        let mut offset = section.offset;
        for chunk in &section.chunks {
            let part = medulla_catalog_types::connector_pack::PackSection {
                offset,
                length: chunk.length,
                sha256: chunk.sha256,
                chunks: Vec::new(),
            };
            let Ok(bytes) = section_bytes(self.archive, &part) else {
                self.reject(
                    PackViolationCode::MalformedSections,
                    Some(&entry.uri),
                    "section chunk is out of range",
                );
                return;
            };
            if Digest256::from_bytes(Sha256::digest(bytes).into()) != chunk.sha256 {
                self.reject(
                    PackViolationCode::PackDigestMismatch,
                    Some(&entry.uri),
                    "section chunk digest differs from archive bytes",
                );
                return;
            }
            offset = offset.saturating_add(chunk.length);
        }
        match medulla_catalog_types::connector_pack::chunked_section_digest(&section.chunks) {
            Ok(digest) if digest == section.sha256 => {}
            _ => self.reject(
                PackViolationCode::PackDigestMismatch,
                Some(&entry.uri),
                "section digest differs from its chunk digests",
            ),
        }
    }

    fn validate_body(&mut self, entry: &PackEntry, body: &[u8]) {
        self.refuse_retired(entry, body);
        self.validate_text_body(entry, body);
        self.validate_json_body(entry, body);
        self.validate_declaration_body(entry, body);
        self.validate_skill_body(entry, body);
        if let Err(detail) = super::skill_files::validate_skill_file(entry) {
            self.reject(PackViolationCode::MalformedIndex, Some(&entry.uri), detail);
        }
    }

    fn validate_text_body(&mut self, entry: &PackEntry, body: &[u8]) {
        if !text_kind(entry.kind) {
            return;
        }
        match std::str::from_utf8(body) {
            Ok(text) if !text.starts_with('\u{feff}') => self.validate_text(entry, text),
            _ => self.reject(
                PackViolationCode::MalformedBody,
                Some(&entry.uri),
                "text body must be UTF-8 without BOM",
            ),
        }
    }

    fn validate_json_body(&mut self, entry: &PackEntry, body: &[u8]) {
        if !json_kind(entry.kind) {
            return;
        }
        let Ok(document) = parse_bounded_json(body) else {
            self.reject(
                PackViolationCode::MalformedBody,
                Some(&entry.uri),
                "entry body is not bounded JSON",
            );
            return;
        };
        if entry.kind == PackEntryKind::Prompt {
            self.validate_prompt_blueprint_body(entry, &document);
        }
        if entry.kind == PackEntryKind::Tool {
            self.validate_named_schemas(entry, &document);
        }
    }

    /// A tool whose body names its schemas has exactly these as sections. A reader of the body
    /// and the engine then see the same arguments (MEDULLA-TYPED-PACKS-R106.15).
    fn validate_named_schemas(&mut self, entry: &PackEntry, document: &serde_json::Value) {
        for (field, section) in [
            ("input_schema", &entry.input_schema),
            ("output_schema", &entry.output_schema),
        ] {
            let Some(named) = document.get(field) else {
                continue;
            };
            let section = section.as_ref();
            let bytes = section.and_then(|section| section_bytes(self.archive, section).ok());
            let given = bytes.map(serde_json::from_slice::<serde_json::Value>);
            // A section that is no JSON is refused with the schemas.
            if !matches!(given, Some(Err(_)))
                && given
                    .and_then(Result::ok)
                    .as_ref()
                    .unwrap_or(&serde_json::Value::Null)
                    != named
            {
                self.reject(
                    PackViolationCode::MalformedBody,
                    Some(&entry.uri),
                    &format!("the tool's body names another {field} than its section holds"),
                );
            }
        }
    }

    /// MEDULLA-DECISION-ENGINE-R814.8: a packaged prompt is refused unless it
    /// matches the canonical blueprint. The detail names field paths only.
    fn validate_prompt_blueprint_body(&mut self, entry: &PackEntry, document: &serde_json::Value) {
        let found = crate::connector_pack_projection::blueprint::validate_prompt_blueprint(
            document,
            &self.prompt_uris,
        );
        if found.is_empty() {
            return;
        }
        let detail = found
            .iter()
            .map(|violation| format!("{} ({})", violation.path, violation.rule))
            .collect::<Vec<_>>()
            .join("; ");
        self.reject(
            PackViolationCode::PromptBlueprintInvalid,
            Some(&entry.uri),
            &detail,
        );
    }

    /// A crosswalk, an external schema and the declaration of the connector keep their author's
    /// digest, so a retired address in one is refused instead of read as another.
    fn refuse_retired(&mut self, entry: &PackEntry, body: &[u8]) {
        let kept = matches!(
            entry.kind,
            PackEntryKind::Crosswalk | PackEntryKind::ExternalSchema
        ) || (entry.kind == PackEntryKind::Resource
            && entry.uri == CONNECTOR_DECLARATION_URI);
        if !kept {
            return;
        }
        let text = String::from_utf8_lossy(body);
        if let Some((old, current)) = crate::retired_terms::first_retired(&text) {
            let instead = current.map_or_else(String::new, |iri| format!("; it is {iri} now"));
            self.reject(
                PackViolationCode::MalformedBody,
                Some(&entry.uri),
                &format!("{old} is a retired address{instead}"),
            );
        }
    }

    fn validate_declaration_body(&mut self, entry: &PackEntry, body: &[u8]) {
        if entry.kind != PackEntryKind::Resource || entry.uri != CONNECTOR_DECLARATION_URI {
            return;
        }
        // An unreadable section is reported by the section checks, not here.
        if section_bytes(self.archive, &entry.body).is_err() {
            return;
        }
        if decode_schema_mappings(body).is_err() {
            self.reject(
                PackViolationCode::MalformedBody,
                Some(&entry.uri),
                "connector declaration schema mappings are invalid",
            );
            return;
        }
        self.validate_contract(entry, body);
    }

    /// MEDULLA-TYPED-PACKS-R101.2: a declaration that carries a `contract` is
    /// mapped to RDF and checked against the contract shapes.
    #[cfg(all(feature = "rdf", feature = "shacl"))]
    fn validate_contract(&mut self, entry: &PackEntry, body: &[u8]) {
        let Ok(declaration) = serde_json::from_slice::<serde_json::Value>(body) else {
            return;
        };
        if declaration.get("contract").is_none() {
            return;
        }
        let refusal = |validator: &mut Self, detail: &str| {
            validator.reject(
                PackViolationCode::ContractShaclViolation,
                Some(&entry.uri),
                detail,
            );
        };
        let Some(shapes) = super::contract_rdf::contract_shapes() else {
            return refusal(self, "contract shapes are not registered");
        };
        let data = match super::contract_rdf::contract_graph(
            self.request.index.connector.as_str(),
            &declaration,
        ) {
            Ok(data) => data,
            Err(_) => return refusal(self, "contract declaration is not mappable to RDF"),
        };
        let report = medulla_shacl::graph_from_turtle(shapes)
            .and_then(|shapes| medulla_shacl::validate(&shapes, &data));
        match report {
            Ok(report) if report.conforms => {}
            Ok(report) => {
                let detail = report
                    .results
                    .iter()
                    .filter_map(|result| result.message.as_deref())
                    .next()
                    .unwrap_or("contract does not conform to the contract shapes")
                    .to_string();
                refusal(self, &detail);
            }
            Err(_) => refusal(self, "contract shapes could not be evaluated"),
        }
    }

    #[cfg(not(all(feature = "rdf", feature = "shacl")))]
    fn validate_contract(&mut self, _entry: &PackEntry, _body: &[u8]) {}

    fn validate_skill_body(&mut self, entry: &PackEntry, body: &[u8]) {
        if entry.kind != PackEntryKind::Skill {
            return;
        }
        if !valid_skill_frontmatter(body, &entry.name) {
            self.reject(
                PackViolationCode::MalformedBody,
                Some(&entry.uri),
                "skill front matter is absent, unsafe, or does not name the entry",
            );
        } else if super::front_matter::declared_skill_type(body).is_err() {
            self.reject(
                PackViolationCode::MalformedBody,
                Some(&entry.uri),
                "skill front-matter skill_type is not skill, workflow, graph or mcp_skill",
            );
        } else if super::front_matter::declared_domain_and_tags(body).is_err() {
            self.reject(
                PackViolationCode::MalformedBody,
                Some(&entry.uri),
                "skill front-matter domain or tags are over their bounds, or a tag is there twice",
            );
        }
    }

    fn validate_text(&mut self, entry: &PackEntry, text: &str) {
        if !matches!(entry.kind, PackEntryKind::Ontology | PackEntryKind::Shapes) {
            return;
        }
        if text
            .lines()
            .any(|line| line.trim_start().starts_with("@base"))
        {
            let code = rdf_invalid_code(entry.kind);
            self.reject(
                code,
                Some(&entry.uri),
                "RDF @base declarations are forbidden",
            );
        }
        match parse_rdf_bounded(entry.kind, text) {
            Ok(()) if entry.kind == PackEntryKind::Ontology => self.validate_ontology(entry, text),
            Ok(()) => self.validate_shapes(entry, text),
            Err((code, detail)) => self.reject(code, Some(&entry.uri), detail),
        }
    }

    fn validate_ontology(&mut self, entry: &PackEntry, text: &str) {
        // Every check judges the document as the engine reads it, so none passes by an old name.
        let admitted = self.admit_text(entry, text);
        let text = admitted.as_str();
        if let Err(detail) = validate_ontology_imports(text, &entry.uri, &self.ontology_iris) {
            self.reject(PackViolationCode::OntologyInvalid, Some(&entry.uri), detail);
        } else if medulla_rdf_update::pack::imports_parent_catalog(text) {
            // MEDULLA-TYPED-PACKS-R105: the served import refuses a pack that
            // names the parent catalog in owl:imports; the builder lifts the
            // reference into an ontology-import: requirement (annotations.rs).
            self.reject(
                PackViolationCode::OntologyPackImportsCore,
                Some(&entry.uri),
                "a pack ontology may not owl:imports the parent catalog; a pack class extends a core class by rdfs:subClassOf",
            );
        } else {
            #[cfg(feature = "rdf")]
            for detail in super::nutrition::nutrient_amount_violations(text) {
                self.reject(
                    PackViolationCode::NutrientIdUnmapped,
                    Some(&entry.uri),
                    &detail,
                );
            }
            // MEDULLA-LEAN-JUSTIFICATION-R005: the proof payload individuals
            // this document declares, collected here with their entry's URI;
            // the digests verify against the registered backend once every
            // entry validated (beside the ontology union check).
            #[cfg(feature = "rdf")]
            {
                let (details, payloads) = proof_payload_individuals(text);
                for detail in details {
                    self.reject(PackViolationCode::MalformedBody, Some(&entry.uri), &detail);
                }
                for payload in payloads {
                    self.proof_payloads.push((entry.uri.clone(), payload));
                }
            }
            self.ontologies.push(admitted);
        }
    }

    /// `text` as the engine reads it (`admitted`). What that changes is a warning of the import
    /// and a line in the log, never silent.
    #[cfg(feature = "rdf")]
    fn admit_text(&mut self, entry: &PackEntry, text: &str) -> String {
        // The document parsed before this call, so it parses here too.
        let Ok(admitted) = admit(text) else {
            return text.to_string();
        };
        if !admitted.untranslated.is_empty() {
            let unknown: Vec<String> = admitted.untranslated.iter().cloned().collect();
            let lead = format!(
                "{} address(es) of a retired namespace have no current one: ",
                unknown.len()
            );
            let code = rdf_invalid_code(entry.kind);
            self.reject(code, Some(&entry.uri), &class_list_detail(&lead, &unknown));
        }
        if !admitted.renamed.is_empty() {
            let renamed: Vec<String> = admitted
                .renamed
                .iter()
                .map(|(old, current)| format!("{old} as {current}"))
                .collect();
            let lead = format!("{} retired term(s) are read as: ", renamed.len());
            self.warn_admitted(entry, class_list_detail(&lead, &renamed));
        }
        admitted.text.unwrap_or_else(|| text.to_string())
    }

    #[cfg(not(feature = "rdf"))]
    fn admit_text(&mut self, _entry: &PackEntry, text: &str) -> String {
        text.to_string()
    }

    /// The code is one that clients of the previous release know: they refuse an unknown one.
    #[cfg(feature = "rdf")]
    fn warn_admitted(&mut self, entry: &PackEntry, detail: String) {
        tracing::warn!(
            connector = self.request.index.connector.as_str(),
            uri = %entry.uri,
            %detail,
            "a pack document is read with changes"
        );
        self.warnings.push(PackWarning {
            code: PackWarningCode::UnresolvedCapabilityIri,
            uri: Some(entry.uri.clone()),
            detail,
        });
    }

    fn validate_shapes(&mut self, entry: &PackEntry, text: &str) {
        for shape in declared_shape_iris(text) {
            if let Some(first) = self.shape_owners.insert(shape.clone(), entry.uri.clone()) {
                self.warnings.push(PackWarning {
                    code: PackWarningCode::DuplicateShapeIri,
                    uri: Some(entry.uri.clone()),
                    detail: format!("shape IRI {shape} is also declared by {first}")
                        .chars()
                        .take(1024)
                        .collect(),
                });
            }
        }
        let text = self.admit_text(entry, text);
        self.shapes.push(text);
    }

    fn validate_schemas(&mut self, entry: &PackEntry) {
        if entry.kind == PackEntryKind::Tool && entry.input_schema.is_none() {
            self.reject(
                PackViolationCode::MissingToolSchema,
                Some(&entry.uri),
                "tool input_schema is required",
            );
        }
        validate_mcp_schemas(self, entry);
        for section in entry.input_schema.iter().chain(entry.output_schema.iter()) {
            self.validate_schema(entry, section);
        }
    }

    fn validate_schema(
        &mut self,
        entry: &PackEntry,
        section: &medulla_catalog_types::connector_pack::PackSection,
    ) {
        let Ok(bytes) = section_bytes(self.archive, section) else {
            return;
        };
        let Ok(value) = parse_bounded_json(bytes) else {
            self.reject(
                PackViolationCode::MalformedBody,
                Some(&entry.uri),
                "schema is not bounded JSON",
            );
            return;
        };
        let is_input = entry
            .input_schema
            .as_ref()
            .is_some_and(|input| std::ptr::eq(section, input));
        if entry.kind == PackEntryKind::Tool
            && is_input
            && value.get("type").and_then(|value| value.as_str()) != Some("object")
        {
            self.reject(
                PackViolationCode::MalformedBody,
                Some(&entry.uri),
                "tool input schema root type must be object",
            );
        }
    }

    fn validate_annotations(&mut self, entry: &PackEntry) {
        let findings = super::annotations::check_annotations(entry.kind, &entry.annotations);
        for (code, detail) in findings.violations {
            self.reject(code, Some(&entry.uri), detail);
        }
        for (code, detail) in findings.warnings {
            self.warnings.push(PackWarning {
                code,
                uri: Some(entry.uri.clone()),
                detail,
            });
        }
    }

    fn reject(&mut self, code: PackViolationCode, uri: Option<&str>, detail: &str) {
        self.violations.push(violation(code, uri, detail));
    }
}

fn validate_uri_kind(validator: &mut IndexValidator<'_>, entry: &PackEntry) {
    if matches!(
        entry.kind,
        PackEntryKind::Resource | PackEntryKind::ResourceTemplate
    ) {
        if !generic_mcp_uri(&entry.uri) {
            validator.reject(
                PackViolationCode::MalformedIndex,
                Some(&entry.uri),
                "MCP resource URI/template must have an absolute URI scheme",
            );
        }
    } else if !entry.uri.starts_with(uri_prefix(entry.kind)) {
        validator.reject(
            PackViolationCode::MalformedIndex,
            Some(&entry.uri),
            "entry URI scheme does not match its kind",
        );
    }
}

fn validate_mcp_schemas(validator: &mut IndexValidator<'_>, entry: &PackEntry) {
    if entry.kind == PackEntryKind::Resource && entry.output_schema.is_none() {
        validator.reject(
            PackViolationCode::MalformedBody,
            Some(&entry.uri),
            "resource content schema is required",
        );
    }
    if entry.kind == PackEntryKind::ResourceTemplate
        && (entry.input_schema.is_none() || entry.output_schema.is_none())
    {
        validator.reject(
            PackViolationCode::MalformedBody,
            Some(&entry.uri),
            "resource template argument and result schemas are required",
        );
    }
}

fn canonical_identity(entry: &PackEntry) -> bool {
    entry.uri.trim() == entry.uri
        && !entry.uri.is_empty()
        && entry.name.trim() == entry.name
        && !entry.name.is_empty()
        && entry.name.len() <= 256
        && !entry.name.chars().any(char::is_control)
}

fn generic_mcp_uri(uri: &str) -> bool {
    let scheme_end = uri.find(':').unwrap_or_default();
    scheme_end > 0
        && uri[..scheme_end].bytes().enumerate().all(|(index, byte)| {
            byte.is_ascii_alphabetic()
                || (index > 0 && (byte.is_ascii_digit() || matches!(byte, b'+' | b'-' | b'.')))
        })
}

fn finish_validation(validator: &mut IndexValidator<'_>) {
    validator.ranges.sort_unstable();
    let mut cursor = 0;
    let mut malformed = false;
    for (start, end) in validator.ranges.clone() {
        if start != cursor || end < start {
            validator.reject(
                PackViolationCode::MalformedSections,
                None,
                "archive sections must be non-overlapping and cover the archive exactly",
            );
            malformed = true;
            break;
        }
        cursor = end;
    }
    if malformed || cursor != validator.archive.len() as u64 {
        validator.reject(
            PackViolationCode::MalformedSections,
            None,
            "archive sections do not cover the complete archive",
        );
    }
    // The shapes compiled from the pack's object-model declarations join the pack
    // shape set the union below cross-validates (MEDULLA-TYPED-PACKS-R650.3).
    let mut shapes = validator.shapes.clone();
    shapes.extend(flag_object_model(validator));
    if let Err((code, detail)) = validate_rdf_unions(&validator.ontologies, &shapes) {
        validator.reject(code, None, detail);
    }
    // MEDULLA-LEAN-JUSTIFICATION-R005: the proof payload individuals the pack
    // declares verify against the engine's ONE prover backend right beside
    // the ontology union validation: one batched invocation, metered through
    // the ONE derivation-step counter family (R004). A payload whose digests
    // do not verify refuses by its typed code and the pack imports without
    // that justification; an unverified payload never becomes a PROVEN
    // justification, and a pack with no payloads imports with an empty
    // justification set — never an error.
    #[cfg(feature = "rdf")]
    verify_proof_payload_imports(validator);
    flag_ontology_orphans(validator);
    #[cfg(feature = "rdf")]
    {
        core_classes::flag_core_conflicts(validator);
        surface::check_surface(validator);
    }
}

/// MEDULLA-LEAN-JUSTIFICATION-R005: the proof payload individuals one Turtle
/// document declares. Each individual typed [`PROOF_PAYLOAD_CLASS`] names its
/// claim IRI ([`PROOF_PAYLOAD_CLAIM`]), the formalized theorem statement
/// ([`PROOF_PAYLOAD_STATEMENT`]), the claimed theorem-statement digest
/// ([`PROOF_PAYLOAD_THEOREM_DIGEST`]), the claimed toolchain digest
/// ([`PROOF_PAYLOAD_TOOLCHAIN_DIGEST`]) and the connector workspace's check
/// target — the project directory ([`PROOF_PAYLOAD_PROJECT_DIR`]), the file
/// ([`PROOF_PAYLOAD_FILE`]) and the declaration
/// ([`PROOF_PAYLOAD_DECLARATION`]) of the `lean_check` call (the engine holds
/// them as references only, MEDULLA-LEAN-JUSTIFICATION-R001). An individual
/// missing any of the six is a malformed proof payload, named by its own
/// violation detail. An unparseable document declares nothing: the RDF
/// validation reports it.
#[cfg(feature = "rdf")]
fn proof_payload_individuals(text: &str) -> (Vec<String>, Vec<ProofPayload>) {
    use medulla_rdf::oxrdf::{NamedOrBlankNode, Term};
    const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
    let Ok(triples) = medulla_rdf::mapping::parse_turtle(text) else {
        return (Vec::new(), Vec::new());
    };
    let mut violations = Vec::new();
    let mut payloads = Vec::new();
    for triple in triples.iter() {
        let NamedOrBlankNode::NamedNode(subject) = &triple.subject else {
            continue;
        };
        let is_payload_type = triple.predicate.as_str() == RDF_TYPE
            && matches!(
                &triple.object,
                Term::NamedNode(node) if node.as_str() == PROOF_PAYLOAD_CLASS
            );
        if !is_payload_type {
            continue;
        }
        let subject = subject.to_string();
        let subject_node = triple.subject.clone();
        let object_of = |property: &str| {
            triples
                .iter()
                .find(|t| t.subject == subject_node && t.predicate.as_str() == property)
                .map(|t| t.object.clone())
        };
        let claim = match object_of(PROOF_PAYLOAD_CLAIM) {
            Some(Term::NamedNode(node)) => node.as_str().to_string(),
            _ => {
                violations.push(format!(
                    "MALFORMED_BODY: proof payload individual {subject} does not name its claim IRI ({PROOF_PAYLOAD_CLAIM})"
                ));
                continue;
            }
        };
        let text_of = |property: &str| -> Option<String> {
            match object_of(property) {
                Some(Term::Literal(literal)) => Some(literal.value().to_string()),
                _ => None,
            }
        };
        let found = [
            text_of(PROOF_PAYLOAD_STATEMENT),
            text_of(PROOF_PAYLOAD_THEOREM_DIGEST),
            text_of(PROOF_PAYLOAD_TOOLCHAIN_DIGEST),
            text_of(PROOF_PAYLOAD_PROJECT_DIR),
            text_of(PROOF_PAYLOAD_FILE),
            text_of(PROOF_PAYLOAD_DECLARATION),
        ];
        let missing: Vec<&str> = [
            PROOF_PAYLOAD_STATEMENT,
            PROOF_PAYLOAD_THEOREM_DIGEST,
            PROOF_PAYLOAD_TOOLCHAIN_DIGEST,
            PROOF_PAYLOAD_PROJECT_DIR,
            PROOF_PAYLOAD_FILE,
            PROOF_PAYLOAD_DECLARATION,
        ]
        .into_iter()
        .zip(found.iter())
        .filter(|(_, value)| value.is_none())
        .map(|(property, _)| property)
        .collect();
        if let [Some(theorem_statement), Some(theorem_digest), Some(toolchain_digest), Some(project_dir), Some(file), Some(declaration)] =
            found
        {
            payloads.push(ProofPayload {
                claim_iri: claim,
                theorem_statement,
                theorem_digest,
                toolchain_digest,
                check_target: CheckTarget {
                    project_dir,
                    file,
                    declaration,
                },
            });
        } else {
            violations.push(format!(
                "MALFORMED_BODY: proof payload individual {subject} does not name {}",
                missing.join(", ")
            ));
        }
    }
    (violations, payloads)
}

/// MEDULLA-LEAN-JUSTIFICATION-R005: verify the pack's proof payload
/// individuals through the engine's ONE prover backend (the lean-mcp client
/// adapter — the connector's `lean_check` through the configured door) and
/// record what verified. The whole batch rides one backend invocation
/// ([`medulla_prover::verify_proof_payloads`]), metered through the ONE
/// derivation-step counter family with the knob-bounded step value (R004).
/// A payload whose digests verify and whose receipt is passing and
/// `sorry`-free becomes a recorded proof justification; a payload that does
/// not is named by its warning code — the typed refusal's own code, the
/// connector's own refusal, or `PROOF_NOT_PROVEN` for a non-passing receipt
/// (R007 rule 5) — and the pack imports without that justification.
#[cfg(feature = "rdf")]
fn verify_proof_payload_imports(validator: &mut IndexValidator<'_>) {
    if validator.proof_payloads.is_empty() {
        return;
    }
    let max_steps = medulla_work_types::scheduler_config::reasoning_knobs().prover_max_steps;
    let pairs: Vec<(String, ProofPayload)> = std::mem::take(&mut validator.proof_payloads);
    let payloads: Vec<ProofPayload> = pairs.iter().map(|(_, payload)| payload.clone()).collect();
    let outcomes = match medulla_prover::production_backend() {
        Some(backend) => {
            medulla_prover::verify_proof_payloads(&payloads, backend.as_ref(), max_steps)
        }
        // The registry's slot is never empty on this route; were it ever,
        // every payload stays unverified and the pack imports without them
        // (fail closed, R001/D4).
        None => payloads
            .iter()
            .map(|_| {
                Err(medulla_prover::ProofPayloadFailure::Refusal(
                    medulla_prover::ProverRefusal::unavailable(),
                ))
            })
            .collect(),
    };
    for ((uri, payload), outcome) in pairs.into_iter().zip(outcomes) {
        match outcome {
            Ok(verification) => validator.proof_justifications.push(PackProofJustification {
                claim_iri: verification.claim_iri,
                theorem_digest: verification.theorem_digest,
                toolchain_digest: verification.toolchain_digest,
            }),
            Err(failure) => validator.warnings.push(PackWarning {
                code: proof_warning_code_of(&failure),
                uri: Some(uri),
                detail: format!(
                    "{}: proof payload for {} does not verify against the connector's check",
                    failure, payload.claim_iri
                )
                .chars()
                .take(1024)
                .collect(),
            }),
        }
    }
}

/// The warning code one proof-payload failure carries (MEDULLA-
/// LEAN-JUSTIFICATION-R005/R007): the engine's typed refusal's own code; a
/// connector's own tool-level refusal maps to `ProverUnavailable` — the
/// warning channel is advisory, not a method error contract — with the
/// connector's verbatim text riding the detail; a non-passing receipt maps
/// to `ProofNotProven`, never the digest code (R007 rule 5); any other
/// engine refusal is the digest mismatch, the only remaining typed shape.
#[cfg(feature = "rdf")]
fn proof_warning_code_of(failure: &medulla_prover::ProofPayloadFailure) -> PackWarningCode {
    match failure {
        medulla_prover::ProofPayloadFailure::Refusal(refusal) => match refusal.code {
            medulla_prover::ProverRefusalCode::ProverUnavailable => {
                PackWarningCode::ProverUnavailable
            }
            medulla_prover::ProverRefusalCode::ProverBudgetExceeded => {
                PackWarningCode::ProverBudgetExceeded
            }
            _ => PackWarningCode::ProofDigestMismatch,
        },
        medulla_prover::ProofPayloadFailure::Connector(_) => PackWarningCode::ProverUnavailable,
        medulla_prover::ProofPayloadFailure::ReceiptNotPassing => PackWarningCode::ProofNotProven,
    }
}

/// The bounded `ONTOLOGY_ORPHAN` detail: the count, then as many class IRIs as
/// fit in one kibibyte.
#[cfg(feature = "rdf")]
pub fn orphan_detail(orphans: &[String]) -> String {
    let lead = format!(
        "{} class(es) have no rdfs:subClassOf path to the parent catalog: ",
        orphans.len()
    );
    class_list_detail(&lead, orphans)
}

/// `lead`, then as many of `classes` as fit in one kibibyte.
#[cfg(feature = "rdf")]
fn class_list_detail(lead: &str, classes: &[String]) -> String {
    let mut detail = lead.to_string();
    for (index, class) in classes.iter().enumerate() {
        let item = if index == 0 {
            class.clone()
        } else {
            format!(", {class}")
        };
        if detail.len() + item.len() > 1024 {
            detail.truncate(1020.min(detail.len()));
            detail.push_str(" ...");
            break;
        }
        detail.push_str(&item);
    }
    detail
}

#[cfg(feature = "rdf")]
pub fn parent_classes() -> &'static BTreeSet<String> {
    static CLASSES: std::sync::OnceLock<BTreeSet<String>> = std::sync::OnceLock::new();
    CLASSES.get_or_init(|| {
        medulla_graph_schema_sources::GraphSchemaSources::default()
            .ontologies()
            .flat_map(|(_, text)| medulla_rdf_update::pack::declared_classes_and_ontologies(text).0)
            .collect()
    })
}

/// Refuse a pack whose ontology declares a class with no subclass path to a
/// parent-catalog class (MEDULLA-TYPED-PACKS-R105.1), or whose ontology
/// document is not valid Turtle (MEDULLA-TYPED-PACKS-R105.1.1): the orphan
/// computation fails closed and the import refuses instead of inheriting a
/// swallowed parse. The served pre-parse (`parse_rdf_bounded`) normally refuses
/// an unparseable entry first, by entry URI; this is the backstop for every
/// other caller of the computation.
#[cfg(feature = "rdf")]
fn flag_ontology_orphans(validator: &mut IndexValidator<'_>) {
    if validator.ontologies.is_empty() {
        return;
    }
    let documents: Vec<&str> = validator.ontologies.iter().map(String::as_str).collect();
    let orphans =
        match medulla_rdf_update::pack::ontology_orphan_classes(&documents, parent_classes()) {
            Ok(orphans) => orphans,
            Err(refusal) => {
                validator.reject(
                    PackViolationCode::OntologyInvalid,
                    None,
                    &format!(
                        "{} (pack ontology document {})",
                        refusal.reason(),
                        refusal.document + 1
                    ),
                );
                return;
            }
        };
    if orphans.is_empty() {
        return;
    }
    let detail = orphan_detail(&orphans);
    validator.reject(PackViolationCode::OntologyOrphan, None, &detail);
}

#[cfg(not(feature = "rdf"))]
fn flag_ontology_orphans(_validator: &mut IndexValidator<'_>) {}

/// Convert one compiled shape triple to an RDF triple. `medulla-core` returns its own
/// triple type so it never depends on `medulla-rdf`; this is the one conversion
/// (MEDULLA-TYPED-PACKS-R650.2).
#[cfg(feature = "rdf")]
pub fn shape_triple_to_rdf(
    triple: &medulla_core_lifecycle::ontology::object_model::ShapeTriple,
) -> Result<medulla_rdf::oxrdf::Triple, String> {
    use medulla_core_lifecycle::ontology::object_model::ShapeTerm;
    use medulla_rdf::oxrdf::{Literal, NamedNode, Term, Triple};

    let named = |iri: &str| {
        NamedNode::new(iri).map_err(|error| format!("compiled shape IRI is invalid: {error}"))
    };
    let object = match &triple.object {
        ShapeTerm::Iri(iri) => Term::from(named(iri)?),
        ShapeTerm::Literal {
            lexical,
            datatype: Some(datatype),
        } => Term::from(Literal::new_typed_literal(
            lexical.clone(),
            named(datatype)?,
        )),
        ShapeTerm::Literal {
            lexical,
            datatype: None,
        } => Term::from(Literal::new_simple_literal(lexical.clone())),
    };
    Ok(Triple::new(
        named(&triple.subject)?,
        named(&triple.predicate)?,
        object,
    ))
}

/// The shapes compiled from the object-model declarations of `ontologies`, as one
/// N-Triples document; empty when the ontologies declare none. The one place a pack
/// head's ontologies become shapes: the import cross-validates the result and the
/// schema attach hands it to the guard policy.
#[cfg(feature = "rdf")]
pub fn object_model_shapes_document(ontologies: &[&str]) -> Result<String, String> {
    let model = medulla_rdf_update::pack::object_model::extract_object_model(ontologies).map_err(
        |error| {
            format!(
                "OBJECT_MODEL_INVALID: {}: {}",
                error.subject(),
                error.reason()
            )
        },
    )?;
    compiled_shapes_document(&model)
}

/// One model's compiled shapes as N-Triples, one statement per line, in the
/// compiler's sorted order.
#[cfg(feature = "rdf")]
pub fn compiled_shapes_document(
    model: &medulla_core_lifecycle::ontology::object_model::ObjectModel,
) -> Result<String, String> {
    let mut body = String::new();
    for shape in medulla_core_lifecycle::ontology::object_model::compile_shapes(model) {
        // `Triple`'s Display is the statement without its terminating ` .`.
        body.push_str(&format!("{} .\n", shape_triple_to_rdf(&shape)?));
    }
    Ok(body)
}

/// Extract the pack's object model; refuse a malformed declaration with
/// `OBJECT_MODEL_INVALID`. Returns the compiled shape document to cross-validate,
/// if the ontologies declare any (MEDULLA-TYPED-PACKS-R650.3).
#[cfg(feature = "rdf")]
fn flag_object_model(validator: &mut IndexValidator<'_>) -> Option<String> {
    if validator.ontologies.is_empty() {
        return None;
    }
    let documents: Vec<&str> = validator.ontologies.iter().map(String::as_str).collect();
    let model = match medulla_rdf_update::pack::object_model::extract_object_model(&documents) {
        Ok(model) => model,
        Err(error) => {
            validator.reject(
                PackViolationCode::ObjectModelInvalid,
                Some(error.subject()),
                error.reason(),
            );
            return None;
        }
    };
    // A class that declares `:implementsInterface` carries every required member;
    // the import commits nothing otherwise (MEDULLA-TYPED-PACKS-R650.4).
    for gap in medulla_core_lifecycle::ontology::object_model::interface_gaps(&model) {
        validator.reject(
            PackViolationCode::InterfaceUnimplemented,
            Some(&gap.class),
            &class_list_detail(
                &format!(
                    "interface {} requires a member the class lacks: ",
                    gap.interface
                ),
                &[gap.member],
            ),
        );
    }
    match compiled_shapes_document(&model) {
        Ok(document) if document.is_empty() => None,
        Ok(document) => {
            validator.object_model_shape_digest = Some(Digest256::sha256(document.as_bytes()));
            Some(document)
        }
        Err(detail) => {
            validator.reject(PackViolationCode::ObjectModelInvalid, None, &detail);
            None
        }
    }
}

#[cfg(not(feature = "rdf"))]
fn flag_object_model(_validator: &mut IndexValidator<'_>) -> Option<String> {
    None
}

/// Kinds whose body is SDK-serialized JSON (G8): the server identity, a tool
/// descriptor, a prompt's rendered `prompts/get` capture, a model profile and
/// an A2A card. Every one goes through the one bounded parser.
fn json_kind(kind: PackEntryKind) -> bool {
    matches!(
        kind,
        PackEntryKind::McpServer
            | PackEntryKind::Tool
            | PackEntryKind::Prompt
            | PackEntryKind::ModelProfile
            | PackEntryKind::A2aCard
            | PackEntryKind::Crosswalk
            | PackEntryKind::ConceptPath
            | PackEntryKind::ExternalSchema
    )
}

fn rdf_invalid_code(kind: PackEntryKind) -> PackViolationCode {
    if kind == PackEntryKind::Ontology {
        PackViolationCode::OntologyInvalid
    } else {
        PackViolationCode::ShapesInvalid
    }
}

fn text_kind(kind: PackEntryKind) -> bool {
    !matches!(
        kind,
        PackEntryKind::A2aCard
            | PackEntryKind::ModelProfile
            | PackEntryKind::Resource
            | PackEntryKind::ResourceTemplate
            | PackEntryKind::SkillFile
            | PackEntryKind::Crosswalk
            | PackEntryKind::ConceptPath
            | PackEntryKind::ExternalSchema
    )
}

#[cfg(feature = "rdf")]
use medulla_rdf_update::pack::{declared_shape_iris, validate_ontology_imports};

#[cfg(feature = "rdf")]
fn parse_rdf_bounded(
    kind: PackEntryKind,
    text: &str,
) -> Result<(), (PackViolationCode, &'static str)> {
    medulla_rdf_update::pack::validate_document(rdf_invalid_code(kind), text)
}

#[cfg(not(feature = "rdf"))]
pub fn validate_ontology_imports(
    _text: &str,
    _current: &str,
    _allowed: &BTreeSet<&str>,
) -> Result<(), &'static str> {
    Err("RDF validation is unavailable in this build")
}

#[cfg(not(feature = "rdf"))]
pub fn declared_shape_iris(_text: &str) -> BTreeSet<String> {
    BTreeSet::new()
}

#[cfg(not(feature = "rdf"))]
fn parse_rdf_bounded(
    _kind: PackEntryKind,
    _text: &str,
) -> Result<(), (PackViolationCode, &'static str)> {
    Err((
        PackViolationCode::ValidationBudgetExceeded,
        "RDF validation is unavailable in this build",
    ))
}

#[cfg(all(feature = "owl", feature = "shacl"))]
fn validate_rdf_unions(
    ontologies: &[String],
    shapes: &[String],
) -> Result<(), (PackViolationCode, &'static str)> {
    if ontologies.is_empty() && shapes.is_empty() {
        return Ok(());
    }
    let ontology = medulla_rdf_update::pack::union::scoped_union(ontologies).map_err(|_| {
        (
            PackViolationCode::OntologyInvalid,
            "an ontology file is not valid Turtle",
        )
    })?;
    let triples = ontology.triples;
    if triples.len() > 100_000 {
        return Err((
            PackViolationCode::ValidationBudgetExceeded,
            "ontology union exceeds the triple validation budget",
        ));
    }
    // G14 (EH-119, EH-355 ruling (c)): the EL+/RL classification and then the
    // full-ABox tableau, each inside one deterministic step budget -- the same
    // verdict on every host, and the same budget the schema attach uses.
    const MAX_REASONING_STEPS: u64 = 10_000_000;
    match medulla_reasoner::tableau::check_pack_ontology(&triples, MAX_REASONING_STEPS) {
        Ok(()) => {}
        Err(medulla_reasoner::tableau::BoundedCheckRefusal::Inconsistent { .. }) => {
            return Err((
                PackViolationCode::OntologyInconsistent,
                "ontology union is inconsistent: an unsatisfiable class or individual",
            ));
        }
        Err(medulla_reasoner::tableau::BoundedCheckRefusal::BudgetExceeded { .. }) => {
            return Err((
                PackViolationCode::ValidationBudgetExceeded,
                "ontology reasoning exceeds the deterministic step budget",
            ));
        }
    }
    if shapes.is_empty() {
        return Ok(());
    }
    validate_shapes_union(shapes, &triples)
}

/// The deterministic evaluation budget of one SHACL run: shape triples times ontology triples.
#[cfg(all(feature = "owl", feature = "shacl"))]
pub const MAX_SHACL_STEPS: usize = 10_000_000;

/// G15/G16 over the file-scoped shapes union, against the ontology union.
#[cfg(all(feature = "owl", feature = "shacl"))]
pub fn validate_shapes_union(
    shapes: &[String],
    ontology: &[medulla_rdf::oxrdf::Triple],
) -> Result<(), (PackViolationCode, &'static str)> {
    validate_shapes_union_bounded(shapes, ontology, MAX_SHACL_STEPS)
}

/// MEDULLA-TYPED-PACKS-R023.3: the shapes run against the ontology one slice at a time. The
/// step bound applies to one slice (shape triples times that slice's triples), not to the
/// union; the result is the union of the slice results.
#[cfg(all(feature = "owl", feature = "shacl"))]
pub fn validate_shapes_union_bounded(
    shapes: &[String],
    ontology: &[medulla_rdf::oxrdf::Triple],
    max_steps: usize,
) -> Result<(), (PackViolationCode, &'static str)> {
    let shape_union = medulla_rdf_update::pack::union::scoped_union(shapes).map_err(|_| {
        (
            PackViolationCode::ShapesInvalid,
            "a shapes file is not valid Turtle",
        )
    })?;
    let shape_triples = shape_union.triples;
    let shape_graph = shape_union.ntriples;
    // The ICV parser represents unsupported paths but ignores them during
    // evaluation. A pack must refuse one rather than silently drop a declared
    // constraint (G15): this build supports only predicate paths.
    const SH_PATH: &str = "http://www.w3.org/ns/shacl#path";
    if shape_triples.iter().any(|triple| {
        triple.predicate.as_str() == SH_PATH
            && !matches!(&triple.object, medulla_rdf::oxrdf::Term::NamedNode(_))
    }) {
        return Err((
            PackViolationCode::ShapesInvalid,
            "SHACL property paths must be predicate IRIs",
        ));
    }
    let slice_bound = (max_steps / shape_triples.len().max(1)).max(1);
    let mut slices = medulla_rdf_update::pack::union::subject_slices(ontology, slice_bound);
    if slices.is_empty() {
        slices.push(medulla_rdf_update::pack::union::RdfUnion {
            triples: Vec::new(),
            ntriples: String::new(),
        });
    }
    if slices
        .iter()
        .any(|slice| slice.triples.len().max(1) > slice_bound)
    {
        return Err((
            PackViolationCode::ValidationBudgetExceeded,
            "SHACL validation exceeds the deterministic evaluation budget",
        ));
    }
    if shape_triples.iter().any(sparql_constraint_names_service) {
        return Err((
            PackViolationCode::ShapesInvalid,
            "SHACL SPARQL SERVICE constraints are forbidden",
        ));
    }
    let policy = medulla_shacl::IcvPolicy::from_turtle(&shape_graph).map_err(|_| {
        (
            PackViolationCode::ShapesInvalid,
            "shapes union is not a supported ICV policy",
        )
    })?;
    policy.compiled().require_applied_targets().map_err(|_| {
        (
            PackViolationCode::ShapesInvalid,
            "a shape selects its nodes with sh:target, which is not evaluated",
        )
    })?;
    for slice in &slices {
        let report =
            medulla_shacl::validate_icv_turtle(&shape_graph, &slice.ntriples).map_err(|_| {
                (
                    PackViolationCode::ShapesInvalid,
                    "SHACL validation could not evaluate the shapes union",
                )
            })?;
        if !report.conforms {
            return Err((
                PackViolationCode::ShaclViolation,
                "ontology union does not conform to the shapes union",
            ));
        }
    }
    Ok(())
}

/// A SHACL-SPARQL constraint (`sh:select` / `sh:ask`) whose query names the
/// `SERVICE` keyword. Only constraint queries can federate: the word in a
/// label, comment or IRI of a shape is not a SERVICE clause.
#[cfg(all(feature = "owl", feature = "shacl"))]
fn sparql_constraint_names_service(triple: &medulla_rdf::oxrdf::Triple) -> bool {
    const SH_SELECT: &str = "http://www.w3.org/ns/shacl#select";
    const SH_ASK: &str = "http://www.w3.org/ns/shacl#ask";
    let predicate = triple.predicate.as_str();
    let medulla_rdf::oxrdf::Term::Literal(query) = &triple.object else {
        return false;
    };
    (predicate == SH_SELECT || predicate == SH_ASK)
        && query
            .value()
            .split(|c: char| c.is_whitespace() || matches!(c, '{' | '}' | '(' | ')'))
            .any(|token| token.eq_ignore_ascii_case("SERVICE"))
}

#[cfg(not(all(feature = "owl", feature = "shacl")))]
fn validate_rdf_unions(
    ontologies: &[String],
    shapes: &[String],
) -> Result<(), (PackViolationCode, &'static str)> {
    if ontologies.is_empty() && shapes.is_empty() {
        Ok(())
    } else {
        Err((
            PackViolationCode::ValidationBudgetExceeded,
            "OWL and SHACL validation are unavailable in this build",
        ))
    }
}

pub fn entry_description(entry: &PackEntry, body: &[u8]) -> Option<String> {
    if entry.kind == PackEntryKind::Skill {
        return super::front_matter::front_matter_value(body, "description");
    }
    serde_json::from_slice::<serde_json::Value>(body)
        .ok()?
        .get("description")?
        .as_str()
        .map(|value| value.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|value| !value.is_empty())
}

pub fn valid_skill_frontmatter(body: &[u8], expected_name: &str) -> bool {
    let Ok(text) = std::str::from_utf8(body) else {
        return false;
    };
    let Some(rest) = text
        .strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))
    else {
        return false;
    };
    let end = rest.find("\n---\n").or_else(|| rest.find("\r\n---\r\n"));
    let Some(end) = end.filter(|end| *end <= 16 * 1024) else {
        return false;
    };
    let front = &rest[..end];
    if super::front_matter::has_expansion_marker(front) {
        return false;
    }
    let mut name = None;
    let mut description = None;
    for line in front.lines() {
        let line = line.trim_end_matches('\r');
        if line.chars().next().is_some_and(char::is_whitespace)
            || line.trim_start().starts_with('-')
        {
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            return false;
        };
        let value = value.trim();
        match key.trim() {
            "name" => name = Some(value.trim_matches(&['\'', '"'][..])),
            "description" => description = Some(value),
            _ => {}
        }
    }
    name == Some(expected_name) && description.is_some_and(|value| !value.is_empty())
}
pub fn section_bytes<'a>(
    archive: &'a [u8],
    section: &medulla_catalog_types::connector_pack::PackSection,
) -> Result<&'a [u8], String> {
    let start =
        usize::try_from(section.offset).map_err(|_| "section offset overflow".to_string())?;
    let end = usize::try_from(
        section
            .offset
            .checked_add(section.length)
            .ok_or_else(|| "section range overflow".to_string())?,
    )
    .map_err(|_| "section end overflow".to_string())?;
    archive
        .get(start..end)
        .ok_or_else(|| "section outside archive".to_string())
}

/// Whether every byte of `section` is a byte of `body`. An empty section or a range that does not
/// fit a number is in no body.
fn lies_within(
    section: &medulla_catalog_types::connector_pack::PackSection,
    body: &medulla_catalog_types::connector_pack::PackSection,
) -> bool {
    let end =
        |of: &medulla_catalog_types::connector_pack::PackSection| of.offset.checked_add(of.length);
    match (end(section), end(body)) {
        (Some(section_end), Some(body_end)) => {
            section.length > 0 && section.offset >= body.offset && section_end <= body_end
        }
        _ => false,
    }
}

pub fn violation(code: PackViolationCode, uri: Option<&str>, detail: &str) -> PackViolation {
    PackViolation {
        code,
        uri: uri.map(str::to_string),
        detail: detail.chars().take(1024).collect(),
    }
}

#[cfg(test)]
mod mcp_resource_uri_tests {
    use super::generic_mcp_uri;

    #[test]
    fn accepts_generic_absolute_resource_uris_and_templates() {
        assert!(generic_mcp_uri("file:///srv/catalog/item.json"));
        assert!(generic_mcp_uri("https://example.test/items/{item_id}"));
        assert!(generic_mcp_uri("company+graph://tenant/{kind}/{id}"));
    }

    #[test]
    fn rejects_relative_or_malformed_resource_uris() {
        assert!(!generic_mcp_uri("resources/item.json"));
        assert!(!generic_mcp_uri(":missing-scheme"));
        assert!(!generic_mcp_uri("1invalid://item"));
    }
}

#[cfg(test)]
mod duplicate_component_id_wiring_tests {
    use super::{check_duplicate_component_ids, PackEntry, PackEntryKind, PackViolationCode};
    use medulla_catalog_types::{connector_pack::PackAnnotations, connector_pack::PackSection};
    use medulla_method_contract::contract::Digest256;

    fn entry(name: &str, uri: &str) -> PackEntry {
        PackEntry {
            kind: PackEntryKind::Tool,
            uri: uri.to_string(),
            name: name.to_string(),
            media_type: "application/json".to_string(),
            body: PackSection {
                offset: 0,
                length: 0,
                sha256: Digest256::from_bytes([0u8; 32]),
                chunks: Vec::new(),
            },
            input_schema: None,
            output_schema: None,
            annotations: PackAnnotations::default(),
            references: Default::default(),
        }
    }

    // spec: MEDULLA-DECISION-ENGINE-R075.2
    #[test]
    fn the_real_entry_point_calls_the_shared_duplicate_id_check() {
        let a = entry("search", "tool://connector/a");
        let b = entry("search", "tool://connector/b");
        let all: Vec<&PackEntry> = vec![&a, &b];
        let mut violations = Vec::new();
        check_duplicate_component_ids("connector", &all, &mut violations);
        assert!(
            violations
                .iter()
                .any(|v| v.code == PackViolationCode::DuplicateComponentId),
            "wiring check_unique_component_ids into validate_index must reject \
             two entries minting the same component id, got {violations:?}"
        );
    }

    #[test]
    fn distinct_names_mint_distinct_ids_and_are_not_rejected() {
        let a = entry("search", "tool://connector/a");
        let b = entry("fetch", "tool://connector/b");
        let all: Vec<&PackEntry> = vec![&a, &b];
        let mut violations = Vec::new();
        check_duplicate_component_ids("connector", &all, &mut violations);
        assert!(violations.is_empty(), "got {violations:?}");
    }
}

#[cfg(all(test, feature = "owl", feature = "shacl"))]
mod shacl_service_tests {
    use super::sparql_constraint_names_service;
    use medulla_rdf::oxrdf::{Literal, NamedNode, Triple};

    fn triple(predicate: &str, object: &str) -> Triple {
        Triple::new(
            NamedNode::new("urn:shape").unwrap(),
            NamedNode::new(predicate).unwrap(),
            Literal::new_simple_literal(object),
        )
    }

    #[test]
    fn only_a_constraint_query_service_clause_is_refused() {
        let select = "http://www.w3.org/ns/shacl#select";
        assert!(sparql_constraint_names_service(&triple(
            select,
            "SELECT $this WHERE { service <http://x> { ?s ?p ?o } }"
        )));
        assert!(!sparql_constraint_names_service(&triple(
            select,
            "SELECT $this WHERE { $this <urn:service> ?service }"
        )));
        assert!(!sparql_constraint_names_service(&triple(
            "http://www.w3.org/2000/01/rdf-schema#label",
            "Service registration shape"
        )));
    }
}
