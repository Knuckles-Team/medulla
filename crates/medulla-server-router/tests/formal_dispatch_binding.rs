//! spec: MEDULLA-IDENTITY-R764.3
//!
//! The Rust-side binding test of the dispatch-chokepoint model
//! (`formal/models/identity_dispatch.lean`, committed facts in
//! `formal/models/identity_cases.lean` and `formal/identity-manifest.json`).
//!
//! The manifest's static facts are re-checked against the real sources with
//! the generator's own scan scope: production crates only, any path part
//! containing "test" excluded. Re-checked here: every chain link has one
//! definition and one call site, the inner dispatch has exactly one caller
//! (in the file that declares the chokepoint entry), the one registry holds
//! every plane registration and no plane is constructed anywhere else, the
//! handler registry is constructed in the one registry only, every audited
//! `allows_method` site exists in the named source file and sits inside the
//! chokepoint (the manifest carries no allowlist), the committed Lean facts
//! carry the same chains, entry and registrations, and the typed gate
//! refuses each former parallel surface's decision with the model's typed
//! deny reason.
//!
//! The call-graph shape itself (which function encloses which call site) is
//! the generator's tree-sitter extraction, bound by the Python tests
//! (`tests/formal/test_dispatch_chokepoint.py`); this test binds the manifest
//! and the Lean facts to the real bytes.
//!
//! These tests need cargo. This host's cargo guard blocks cargo, so they are
//! written here and run wherever cargo is available; they are NOT a silent
//! skip.

use medulla_identity_core_types::acl::RequestContextClaims;
use medulla_server_api_knob_config::authority_context::{
    MethodGateRefusal, VerifiedRequestContext,
};
use std::path::{Path, PathBuf};

/// The committed generator manifest — the same bytes the drift gate checks.
fn manifest() -> serde_json::Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../formal/identity-manifest.json"
    );
    let text = std::fs::read_to_string(path).expect("read formal/identity-manifest.json");
    serde_json::from_str(&text).expect("parse formal/identity-manifest.json")
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("crate lives under <root>/crates/<name>")
        .to_path_buf()
}

/// The generator's scan scope, restated: every `.rs` file under any
/// `crates/*/src`, minus any path with a part containing "test" (the
/// generator's `_is_test_path`).
fn production_rust_files(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let crates = root.join("crates");
    let mut crate_dirs: Vec<PathBuf> = std::fs::read_dir(&crates)
        .unwrap_or_else(|err| panic!("read {}: {err}", crates.display()))
        .map(|entry| entry.expect("crate entry").path())
        .filter(|path| path.join("src").is_dir())
        .collect();
    crate_dirs.sort();
    for crate_dir in crate_dirs {
        walk_src(&crate_dir.join("src"), root, &mut out);
    }
    out
}

fn walk_src(dir: &Path, root: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|err| panic!("read {}: {err}", dir.display()))
        .map(|entry| entry.expect("entry").path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            walk_src(&path, root, out);
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
            let relative = path
                .strip_prefix(root)
                .unwrap_or_else(|_| panic!("{} is under the root", path.display()));
            let is_test_path = relative.components().any(|part| {
                part.as_os_str()
                    .to_string_lossy()
                    .to_lowercase()
                    .contains("test")
            });
            if !is_test_path {
                out.push(path);
            }
        }
    }
}

/// Occurrences of `needle` in `haystack`, counted on non-overlapping matches.
fn count_occurrences(haystack: &str, needle: &str) -> usize {
    let mut count = 0;
    let mut start = 0;
    while let Some(found) = haystack[start..].find(needle) {
        count += 1;
        start += found + needle.len();
    }
    count
}

/// Occurrences of `needle` in `haystack` whose next character is not a Rust
/// identifier character: `fn dispatch_request_method` must not count the
/// definition of `fn dispatch_request_method_inner`.
fn count_word_prefix(haystack: &str, needle: &str) -> usize {
    let mut count = 0;
    let mut start = 0;
    while let Some(found) = haystack[start..].find(needle) {
        let at = start + found;
        let after = at + needle.len();
        let next_is_word = haystack
            .get(after..after + 1)
            .map(|window| {
                window
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_alphanumeric() || c == '_')
            })
            .unwrap_or(false);
        if !next_is_word {
            count += 1;
        }
        start = after;
    }
    count
}

/// Call sites of `name`: every `name(` occurrence except the one directly
/// preceded by the `fn` keyword (the definition). A generic definition such
/// as `fn dispatch_request_method<'a>(` contributes no `name(` occurrence at
/// all, so it is not subtracted twice.
fn count_call_sites(text: &str, name: &str) -> usize {
    let needle = format!("{name}(");
    let mut calls = 0;
    let mut start = 0;
    while let Some(found) = text[start..].find(needle.as_str()) {
        let at = start + found;
        let preceding = &text[at.saturating_sub(3)..at];
        if !preceding.ends_with("fn ") {
            calls += 1;
        }
        start = at + needle.len();
    }
    calls
}

/// The file texts of the whole production universe, keyed by repo-relative path.
fn production_sources(root: &Path) -> Vec<(String, String)> {
    production_rust_files(root)
        .into_iter()
        .map(|path| {
            let relative = path
                .strip_prefix(root)
                .expect("file is under the root")
                .to_string_lossy()
                .replace('\\', "/");
            let text = std::fs::read_to_string(&path)
                .unwrap_or_else(|err| panic!("read {}: {err}", path.display()));
            (relative, text)
        })
        .collect()
}

/// Every chain link: one definition, one call site, across the whole
/// production universe — the linearity the model's chokepoint theorem needs.
#[test]
fn chain_links_are_linear_in_the_real_sources() {
    let manifest = manifest();
    assert_eq!(manifest["row"].as_str(), Some("MEDULLA-IDENTITY-R764"));
    let root = workspace_root();
    let sources = production_sources(&root);
    let links = manifest["dispatch_facts"]["gateLinks"]
        .as_array()
        .expect("gate links")
        .iter()
        .chain(
            manifest["dispatch_facts"]["serveLinks"]
                .as_array()
                .expect("serve links"),
        );
    for link in links {
        let name = link["fn"].as_str().expect("link fn");
        let expected_defs = link["defs"].as_u64().expect("link defs") as usize;
        let expected_calls = link["calls"].as_u64().expect("link calls") as usize;
        let defs: usize = sources
            .iter()
            .map(|(_, text)| count_word_prefix(text, &format!("fn {name}")))
            .sum();
        let calls: usize = sources
            .iter()
            .map(|(_, text)| count_call_sites(text, name))
            .sum();
        assert_eq!(
            defs, expected_defs,
            "chain link {name}: {defs} definitions in the sources, the manifest says {expected_defs}"
        );
        assert_eq!(
            calls, expected_calls,
            "chain link {name}: {calls} call sites in the sources, the manifest says {expected_calls}"
        );
    }
}

/// The inner dispatch has exactly one caller, and that caller is the file
/// declaring the chokepoint entry `dispatch_with_context`. The exact
/// enclosing-function fact is the generator's tree-sitter extraction (bound
/// by the Python tests); here the one caller must sit in the entry's file.
#[test]
fn inner_dispatch_has_one_caller_in_the_chokepoint_entry_file() {
    let manifest = manifest();
    let entry_callers = manifest["dispatch_facts"]["entryCallers"]
        .as_array()
        .expect("entry callers");
    assert_eq!(entry_callers.len(), 1);
    let entry = entry_callers[0].as_str().expect("entry caller name");
    assert_eq!(entry, "dispatch_with_context");

    let root = workspace_root();
    let sources = production_sources(&root);
    let inner_files: Vec<&(String, String)> = sources
        .iter()
        .filter(|(_, text)| text.contains("dispatch_inner("))
        .collect();
    let inner_defs: usize = inner_files
        .iter()
        .map(|(_, text)| count_word_prefix(text, "fn dispatch_inner"))
        .sum();
    let inner_calls: usize = inner_files
        .iter()
        .map(|(_, text)| count_call_sites(text, "dispatch_inner"))
        .sum();
    assert_eq!(inner_defs, 1, "dispatch_inner must have one definition");
    assert_eq!(
        inner_calls, 1,
        "dispatch_inner must have exactly one call site"
    );
    // The one call site sits in the file that declares the chokepoint entry:
    // `dispatch_with_context` calls `dispatch_inner` and nothing else does.
    assert_eq!(
        inner_files.len(),
        1,
        "dispatch_inner occurrences must all sit in one file"
    );
    let (path, text) = inner_files[0];
    assert_eq!(
        path.as_str(),
        "crates/medulla-server-router/src/dispatch/request_boundary.rs",
        "the dispatch_inner call site moved out of the chokepoint entry file"
    );
    assert!(text.contains("fn dispatch_with_context"));
    let entry_at = text
        .find("fn dispatch_with_context")
        .expect("the entry is declared in the file");
    assert!(
        text[entry_at..].contains("dispatch_inner("),
        "the call site must sit after the entry declaration"
    );
}

/// The one registry holds every plane registration, and no plane handler is
/// constructed anywhere else in the production universe.
#[test]
fn the_registry_holds_every_plane_and_nothing_else_constructs_handlers() {
    let manifest = manifest();
    let registrations = manifest["dispatch_facts"]["registrations"]
        .as_array()
        .expect("registrations");
    assert!(!registrations.is_empty(), "the registry must not be empty");
    let root = workspace_root();
    let sources = production_sources(&root);
    let registry_path = "crates/medulla-server-router/src/dispatch/router.rs";
    // `production_sources` yields `(relative, text)` pairs: the path first,
    // the file text second. Bind the text, not the path — a diagnostic run on
    // the build host proved the old `(registry_text, _)` binding held the
    // 51-byte relative path instead of the registry source, so the needle
    // could never match.
    let (_, registry_text) = sources
        .iter()
        .find(|(path, _)| path.as_str() == registry_path)
        .expect("the registry source exists");
    assert!(
        registry_text.len() > registry_path.len(),
        "the registry source must be the file text, longer than its own path"
    );

    for plane in registrations {
        let needle = format!("PlaneHandler::new(\"{}\"", plane.as_str().expect("plane"));
        assert!(
            registry_text.contains(needle.as_str()),
            "registered plane {} is not registered in the registry source",
            plane.as_str().expect("plane")
        );
    }
    assert_eq!(
        count_occurrences(registry_text, "PlaneHandler::new("),
        registrations.len(),
        "the registry constructs {} planes, the manifest lists {}",
        count_occurrences(registry_text, "PlaneHandler::new("),
        registrations.len()
    );
    for (path, text) in &sources {
        if path.as_str() == registry_path {
            continue;
        }
        assert!(
            !text.contains("PlaneHandler::new("),
            "a plane handler is constructed outside the one registry: {path}"
        );
    }
}

/// The handler registry itself is constructed in the one registry only: no
/// `HandlerRegistry::new(` anywhere else, and every textual `HandlerRegistry {`
/// is the type declaration or its impl block, never a construction site.
#[test]
fn the_handler_registry_is_constructed_in_the_registry_only() {
    let root = workspace_root();
    let sources = production_sources(&root);
    let registry_path = "crates/medulla-server-router/src/dispatch/router.rs";
    for (path, text) in &sources {
        if text.contains("HandlerRegistry::new(") {
            assert_eq!(
                path.as_str(),
                registry_path,
                "HandlerRegistry::new appears outside the one registry: {path}"
            );
        }
        for line in text.lines() {
            if line.contains("HandlerRegistry {") {
                let trimmed = line.trim_start();
                let is_definition = trimmed.starts_with("pub struct HandlerRegistry {")
                    || trimmed.starts_with("struct HandlerRegistry {")
                    || trimmed.starts_with("impl HandlerRegistry {");
                let is_return_type = trimmed.ends_with("-> &'static HandlerRegistry {");
                assert!(
                    is_definition || is_return_type,
                    "a HandlerRegistry construction sits outside the one registry: {path}: {}",
                    line.trim()
                );
            }
        }
    }
    assert!(
        sources
            .iter()
            .any(|(path, text)| path.as_str() == registry_path
                && text.contains("HandlerRegistry::new(")),
        "the one registry must construct the handler registry"
    );
}

/// Every audited `allows_method` site exists in the named source file and
/// sits inside the chokepoint: the manifest carries no allowlist — the
/// generator refuses any site outside the chokepoint instead.
#[test]
fn audited_method_gate_sites_exist_in_the_real_sources() {
    let manifest = manifest();
    assert!(
        manifest.get("parallel_surfaces").is_none(),
        "the manifest carries an allowlist; the generator refuses any \
         method-gate call site outside the chokepoint instead"
    );
    let root = workspace_root();
    let audit = manifest["method_gate_audit"]
        .as_array()
        .expect("method gate audit");
    assert!(!audit.is_empty(), "the audit must not be empty");
    let mut decision_sites = 0;
    for site in audit {
        let path = site["path"].as_str().expect("site path");
        let caller = site["caller"].as_str().expect("site caller");
        assert!(
            site["inside_chokepoint"].as_bool().expect("inside flag"),
            "a site outside the chokepoint is refused by the generator, \
             not disclosed: {path}::{caller}"
        );
        let text = std::fs::read_to_string(root.join(path))
            .unwrap_or_else(|err| panic!("read {path}: {err}"));
        assert!(
            text.contains("allows_method"),
            "audited site {path}::{caller} does not evaluate allows_method"
        );
        assert!(
            text.contains(caller),
            "audited caller {caller} is not named in {path}"
        );
        if caller == "gate_served_method" {
            decision_sites += 1;
        }
    }
    assert_eq!(
        decision_sites, 1,
        "the factored typed gate must be the one audited decision site"
    );
}

/// The one served-method admission chain (MEDULLA-IDENTITY-R764.3): the
/// chain is defined exactly once in the server-auth access module, every
/// typed method-gate decision call site in the production universe sits
/// inside the chain, the admission token is minted only by the chain, and
/// every serving surface admits through the chain. A surface never decides
/// the method gate itself and no second admission path exists.
#[test]
fn the_one_chain_is_the_sole_admission_path() {
    let manifest = manifest();
    let served = &manifest["dispatch_facts"]["servedAdmission"];
    assert_eq!(served["fn"].as_str(), Some("admit_served_method"));
    assert_eq!(served["defs"].as_u64(), Some(1));
    assert_eq!(served["tokenMintSites"].as_u64(), Some(1));
    let callers = served["decisionCallers"]
        .as_array()
        .expect("decision callers");
    assert_eq!(
        callers.len(),
        1,
        "the typed gate's call sites must all sit inside the one chain"
    );
    assert_eq!(callers[0].as_str(), Some("admit_served_method"));

    let root = workspace_root();
    let sources = production_sources(&root);
    let chain_path = "crates/medulla-server-auth/src/access/served_admission.rs";
    let (_, chain_text) = sources
        .iter()
        .find(|(path, _)| path.as_str() == chain_path)
        .expect("the chain source exists");

    // The chain is defined exactly once across the whole production universe.
    let defs: usize = sources
        .iter()
        .map(|(_, text)| count_word_prefix(text, "fn admit_served_method"))
        .sum();
    assert_eq!(
        defs, 1,
        "admit_served_method must be defined exactly once: every surface \
         admits through the one chain"
    );

    // The chain mints the admission token exactly once, and the token is
    // constructed nowhere else: the fields are private and only the chain
    // mints, so no code path reaches an effect without the chain having
    // decided the method first.
    let mints: usize = sources
        .iter()
        .map(|(_, text)| count_occurrences(text, "ServedMethodAdmission { action"))
        .sum();
    assert_eq!(
        mints, 1,
        "the admission token must be minted only by the chain"
    );

    // Every production file that calls the typed gate is either the crate
    // that owns the gate (its definition and its cfg(test) unit tests) or
    // the chain itself: no surface decides the method gate itself.
    let gate_owner = "crates/medulla-server-api-knob-config/src/authority_context.rs";
    for (path, text) in &sources {
        if !text.contains("gate_served_method(") {
            continue;
        }
        assert!(
            path.as_str() == chain_path || path.as_str() == gate_owner,
            "a typed method-gate call site sits outside the one admission \
             chain: {path}"
        );
    }
    // In the chain file the gate call is the chain's own, inside its body.
    assert_eq!(
        count_occurrences(chain_text, "gate_served_method("),
        1,
        "the chain must call the typed gate exactly once"
    );
    let chain_at = chain_text
        .find("fn admit_served_method")
        .expect("the chain is declared in its file");
    let gate_at = chain_text
        .find("gate_served_method(")
        .expect("the chain calls the typed gate");
    assert!(
        gate_at > chain_at,
        "the typed gate call must sit inside the chain's body"
    );

    // Every audited decision site exists in the named source file, and every
    // surface caller the manifest names appears in the production sources.
    let audit = served["decisionAudit"].as_array().expect("decision audit");
    assert!(!audit.is_empty(), "the decision audit must not be empty");
    for site in audit {
        let path = site["path"].as_str().expect("site path");
        let caller = site["caller"].as_str().expect("site caller");
        assert!(
            site["inside_chokepoint"].as_bool().expect("inside flag"),
            "a decision site outside the chain is refused by the generator, \
             not disclosed: {path}::{caller}"
        );
        let text = std::fs::read_to_string(root.join(path))
            .unwrap_or_else(|err| panic!("read {path}: {err}"));
        assert!(
            text.contains("gate_served_method"),
            "audited decision site {path}::{caller} does not call the typed gate"
        );
        assert!(
            text.contains(caller),
            "audited caller {caller} is not named in {path}"
        );
    }
    let surfaces = served["surfaceCallers"]
        .as_array()
        .expect("surface callers");
    assert!(
        !surfaces.is_empty(),
        "no serving surface admits through the chain"
    );
    for caller in surfaces {
        let name = caller.as_str().expect("surface caller");
        assert!(
            sources.iter().any(|(_, text)| text.contains(name)),
            "surface caller {name} is not named in the production sources"
        );
    }
}

/// The ledger's canonical action of a declared method — the action the
/// served surfaces decide with, read from the ledger rather than copied.
fn ledger_action(method_name: &str) -> &'static str {
    medulla_capabilities::method_policy_entries()
        .find(|(name, _, _)| *name == method_name)
        .map(|(_, policy, _)| policy.authz_action)
        .unwrap_or_else(|| panic!("the ledger does not declare {method_name}"))
}

/// A verified context holding `scopes`, the shape the bound surfaces carry.
fn context_with(scopes: &[&str]) -> VerifiedRequestContext {
    VerifiedRequestContext::from_verified_claims(
        RequestContextClaims {
            principal: "agent:binding".to_string(),
            tenant: "tenant-shared".to_string(),
            agent_id: "agent:binding".to_string(),
            scopes: scopes.iter().map(|scope| (*scope).to_string()).collect(),
            ..Default::default()
        },
        "formal-dispatch-binding".to_string(),
    )
}

/// The typed gate refuses each former parallel surface's decision with the
/// model's typed deny reason (MEDULLA-IDENTITY-R764.3): every surface whose
/// serving path does not reach `dispatch_inner` — the GraphQL subscription
/// surface, the HTTP ingest read and write, the jobs delegation admission,
/// the pending-call work-item authority and the two wire surfaces — decides
/// through the chokepoint's gate, and a caller holding none of the
/// surface's scope is refused there with the reason the policy model names.
/// A caller holding the needed aggregate is admitted, and the gate's
/// verdict is exactly `allows_method`'s.
#[test]
fn the_gate_refuses_each_former_surface_with_a_typed_reason() {
    let bare = context_with(&[]);
    let reader = context_with(&["kg:read"]);
    let writer = context_with(&["kg:write"]);

    // The GraphQL subscription surface: the ledger's canonical action with
    // read semantics.
    let graphql = ledger_action("GraphQl");
    assert_eq!(
        bare.gate_served_method(graphql, false),
        Err(MethodGateRefusal::ReadNotHeld)
    );
    assert!(reader.gate_served_method(graphql, false).is_ok());

    // The HTTP ingest seam: the status read and the prepare write.
    assert_eq!(
        bare.gate_served_method("source:ingest", false),
        Err(MethodGateRefusal::ReadNotHeld)
    );
    assert!(reader.gate_served_method("source:ingest", false).is_ok());
    assert_eq!(
        bare.gate_served_method("source:ingest", true),
        Err(MethodGateRefusal::WriteNotHeld)
    );
    assert!(writer.gate_served_method("source:ingest", true).is_ok());

    // The jobs delegation admission.
    assert_eq!(
        bare.gate_served_method("work:delegate", true),
        Err(MethodGateRefusal::WriteNotHeld)
    );
    assert!(writer.gate_served_method("work:delegate", true).is_ok());

    // The pending-call work-item authority.
    assert_eq!(
        bare.gate_served_method("work:write", true),
        Err(MethodGateRefusal::WriteNotHeld)
    );
    assert!(writer.gate_served_method("work:write", true).is_ok());

    // The Bolt session probe and statement gate, and the SQL carrier's
    // signed-request gate: the ledger's Cypher action, read and write.
    let cypher = ledger_action("CypherQuery");
    assert_eq!(
        bare.gate_served_method(cypher, false),
        Err(MethodGateRefusal::ReadNotHeld)
    );
    assert!(reader.gate_served_method(cypher, false).is_ok());
    assert_eq!(
        bare.gate_served_method(cypher, true),
        Err(MethodGateRefusal::WriteNotHeld)
    );
    assert!(writer.gate_served_method(cypher, true).is_ok());

    // The gate's verdict is exactly the method gate's verdict.
    for (context, action, mutates) in [
        (&bare, graphql, false),
        (&bare, "source:ingest", true),
        (&reader, graphql, false),
        (&writer, "work:delegate", true),
        (&writer, cypher, true),
    ] {
        assert_eq!(
            context.gate_served_method(action, mutates).is_ok(),
            context.allows_method(action, mutates),
            "the gate and the method gate disagree on {action} (mutates={mutates})"
        );
    }
}

/// The committed Lean facts carry the same chains, entry and registrations as
/// the manifest: the Rust source, the manifest and the kernel-checked model
/// are one fact set.
#[test]
fn lean_cases_carry_the_same_facts() {
    let manifest = manifest();
    let cases_path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../formal/models/identity_cases.lean"
    );
    let cases = std::fs::read_to_string(cases_path).expect("read the committed Lean cases");

    let links = manifest["dispatch_facts"]["gateLinks"]
        .as_array()
        .expect("gate links")
        .iter()
        .chain(
            manifest["dispatch_facts"]["serveLinks"]
                .as_array()
                .expect("serve links"),
        );
    for link in links {
        let name = link["fn"].as_str().expect("link fn");
        let needle = format!("{{ fn := \"{name}\", defs := 1, calls := 1 }}");
        assert!(
            cases.contains(&needle),
            "the Lean cases do not carry the chain fact for {name}"
        );
    }
    assert!(cases.contains("entryCallers := [\"dispatch_with_context\"]"));
    assert!(cases.contains("registrationsOutsideRegistry := [] }"));

    // The served-admission facts ride the committed cases too: the one chain
    // is defined once, the typed gate's every call site sits inside it, and
    // the admission token is minted only by the chain.
    assert!(cases.contains("def servedAdmissionFacts : ServedAdmissionFacts :="));
    assert!(cases.contains("theorem served_admission_chain_is_one :"));
    let served = &manifest["dispatch_facts"]["servedAdmission"];
    let chain_fn = served["fn"].as_str().expect("chain fn");
    let chain_defs = served["defs"].as_u64().expect("chain defs");
    let token_mints = served["tokenMintSites"].as_u64().expect("token mints");
    let callers = served["decisionCallers"]
        .as_array()
        .expect("decision callers");
    assert!(
        !callers.is_empty(),
        "the chain's decision callers must be bound"
    );
    let caller_lit = callers
        .iter()
        .map(|caller| format!("\"{}\"", caller.as_str().expect("caller")))
        .collect::<Vec<String>>()
        .join(", ");
    assert!(
        cases.contains(&format!("{{ fn := \"{chain_fn}\", defs := {chain_defs},")),
        "the Lean cases do not carry the chain definition fact"
    );
    assert!(
        cases.contains(&format!(
            "decisionCallers := [{caller_lit}], tokenMintSites := {token_mints} }}"
        )),
        "the Lean cases do not carry the chain decision and token facts"
    );
    assert!(
        cases.contains(&format!(
            "servedAdmissionFacts.decisionCallers = [{caller_lit}] ∧"
        )),
        "the Lean chain theorem does not bind the decision callers"
    );
    let registrations = manifest["dispatch_facts"]["registrations"]
        .as_array()
        .expect("registrations");
    let line = cases
        .lines()
        .find(|line| line.trim_start().starts_with(", registrations := ["))
        .expect("the Lean cases carry the registrations line");
    let lean_registrations: Vec<String> = line
        .split('"')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect();
    let manifest_registrations: Vec<String> = registrations
        .iter()
        .map(|plane| plane.as_str().expect("plane").to_owned())
        .collect();
    assert_eq!(lean_registrations, manifest_registrations);

    // The dispatch model carries the chokepoint theorem the row names.
    let model_path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../formal/models/identity_dispatch.lean"
    );
    let model = std::fs::read_to_string(model_path).expect("read the dispatch model");
    assert!(model.contains("theorem eid_single_dispatch_chokepoint"));
    assert!(model.contains("theorem policy_filter_runs_exactly_once"));
    assert!(model.contains("theorem no_second_dispatch_path"));
}
