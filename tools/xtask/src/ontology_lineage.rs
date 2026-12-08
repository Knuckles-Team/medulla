//! MEDULLA-TYPED-PACKS-R818: every bundled ontology module records its source and lineage.
//!
//! Commit-derived lineage is generated at build because landing rewrites SHAs. The committed
//! `*-v1.ttl` sources never carry it. `cargo xtask ontology-lineage --out <dir>` writes each
//! module into `<dir>` (the built catalog output) with four terms added to its header, read from
//! the git history of the build checkout, so the output is deterministic for a given tree and
//! history:
//!
//! - `dcterms:source`: the repository path of the file, as a blob IRI on the main branch;
//! - `dcterms:modified`: the author date (`xsd:date`) of the last commit that changed the module;
//! - `prov:wasDerivedFrom`: the commit that created the file;
//! - `dcterms:replaces`: each retired IRI the hand-curated `.config/ontology-replaces.toml` lists
//!   for the module (authored, not derived from git, so it stays committed).
//!
//! `cargo xtask ontology-lineage` (no argument) is the gate: it generates twice and fails unless
//! every module has every term, the two runs are byte-equal, and no committed source carries a
//! generated term. It does not compare committed bytes.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;

pub const NAME: &str = "ontology-lineage";
pub const SUMMARY: &str =
    "bundled ontology modules get source, modified date, origin commit and replaced IRIs at build (--out <dir> writes them)";

const ONTOLOGY_DIR: &str = "crates/medulla-core/ontology";
const REPLACES: &str = ".config/ontology-replaces.toml";
const SOURCE_BASE: &str = "https://github.com/Knuckles-Team/medulla/blob/main/";
const COMMIT_BASE: &str = "https://github.com/Knuckles-Team/medulla/commit/";
const DCTERMS_PREFIX: &str = "@prefix dcterms: <http://purl.org/dc/terms/> .";
const PROV_PREFIX: &str = "@prefix prov: <http://www.w3.org/ns/prov#> .";
const XSD_PREFIX: &str = "@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .";
/// The terms this generator owns; none may appear in a committed source.
const OWNED: [&str; 4] = [
    "dcterms:source",
    "dcterms:modified",
    "dcterms:replaces",
    "prov:wasDerivedFrom",
];

pub fn run(root: &Path, args: &[String]) -> Result<(), String> {
    match args {
        [] => check(root),
        [flag, dir] if flag == "--out" => {
            let out = Path::new(dir);
            fs::create_dir_all(out).map_err(|e| format!("{dir}: {e}"))?;
            for (file, text) in generate(root)? {
                fs::write(out.join(&file), text).map_err(|e| format!("{dir}/{file}: {e}"))?;
            }
            Ok(())
        }
        _ => Err("usage: cargo xtask ontology-lineage [--out <dir>]".into()),
    }
}

/// The gate: complete, deterministic, and no generated term committed.
fn check(root: &Path) -> Result<(), String> {
    let mut failures = Vec::new();
    for rel in module_files(root)? {
        let text = fs::read_to_string(root.join(&rel)).map_err(|e| format!("{rel}: {e}"))?;
        for term in OWNED {
            if text.lines().any(|l| is_term(l, term)) {
                failures.push(format!("{rel}: a committed source must not carry {term}"));
            }
        }
    }
    let first = generate(root)?;
    let second = generate(root)?;
    if first != second {
        failures.push("two generations of the same tree differ".to_string());
    }
    for (file, text) in &first {
        for term in ["dcterms:source", "dcterms:modified", "prov:wasDerivedFrom"] {
            if !text.lines().any(|l| is_term(l, term)) {
                failures.push(format!("{file}: generated output lacks {term}"));
            }
        }
    }
    if failures.is_empty() {
        return Ok(());
    }
    Err(failures.join("\n"))
}

fn is_term(line: &str, term: &str) -> bool {
    line.strip_prefix("    ")
        .is_some_and(|l| l.starts_with(&format!("{term} ")))
}

/// Every module with its lineage terms written in: `(file name, text)`, sorted by file name.
fn generate(root: &Path) -> Result<Vec<(String, String)>, String> {
    let replaces = curated_replaces(root)?;
    let mut out = Vec::new();
    for rel in module_files(root)? {
        let text = fs::read_to_string(root.join(&rel)).map_err(|e| format!("{rel}: {e}"))?;
        let iri = header_iri(&text).ok_or_else(|| format!("{rel}: no owl:Ontology header"))?;
        let modified = git(root, &["log", "-1", "--format=%as", "--", &rel])?;
        let derived = git(
            root,
            &[
                "log",
                "--follow",
                "--diff-filter=A",
                "--format=%H",
                "--",
                &rel,
            ],
        )?
        .lines()
        .last()
        .unwrap_or_default()
        .to_string();
        if modified.is_empty() || derived.len() != 40 {
            return Err(format!("{rel}: the file has no commit in the history"));
        }
        let facts = Facts {
            source: format!("{SOURCE_BASE}{rel}"),
            modified,
            derived,
            replaces: replaces.get(&iri).cloned().unwrap_or_default(),
        };
        let name = rel.rsplit('/').next().unwrap_or(&rel).to_string();
        out.push((name, apply(&text, &facts)?));
    }
    out.sort();
    Ok(out)
}

/// Everything the generator derives for one module.
struct Facts {
    source: String,
    modified: String,
    derived: String,
    replaces: Vec<String>,
}

/// The curated replaced-IRI table: module IRI to its retired IRIs.
fn curated_replaces(root: &Path) -> Result<BTreeMap<String, Vec<String>>, String> {
    let text = fs::read_to_string(root.join(REPLACES)).map_err(|e| format!("{REPLACES}: {e}"))?;
    let doc: toml_edit::DocumentMut = text.parse().map_err(|e| format!("{REPLACES}: {e}"))?;
    let mut out = BTreeMap::new();
    let table = doc
        .get("replaces")
        .and_then(|t| t.as_table())
        .ok_or_else(|| format!("{REPLACES}: no [replaces] table"))?;
    for (iri, olds) in table.iter() {
        let list = olds
            .as_array()
            .ok_or_else(|| format!("{REPLACES}: {iri} must list its retired IRIs"))?;
        let mut olds: Vec<String> = list
            .iter()
            .filter_map(|v| v.as_str())
            .map(str::to_string)
            .collect();
        olds.sort();
        out.insert(iri.to_string(), olds);
    }
    Ok(out)
}

fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .map_err(|e| format!("git {}: {e}", args.join(" ")))?;
    if !out.status.success() {
        return Err(format!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// The repository-relative paths of every `*-v1.ttl` ontology module.
fn module_files(root: &Path) -> Result<Vec<String>, String> {
    let dir = root.join(ONTOLOGY_DIR);
    let mut out = Vec::new();
    for entry in fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let name = entry
            .map_err(|e| e.to_string())?
            .file_name()
            .to_string_lossy()
            .to_string();
        if !name.ends_with("-v1.ttl") {
            continue;
        }
        let rel = format!("{ONTOLOGY_DIR}/{name}");
        let text = fs::read_to_string(root.join(&rel)).map_err(|e| format!("{rel}: {e}"))?;
        if header_iri(&text).is_some() {
            out.push(rel);
        }
    }
    out.sort();
    Ok(out)
}

/// The IRI of the `owl:Ontology` header, when the document has one.
fn header_iri(text: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let rest = line.strip_prefix('<')?;
        let (iri, tail) = rest.split_once('>')?;
        tail.trim_start()
            .starts_with("a owl:Ontology")
            .then(|| iri.to_string())
    })
}

/// The module text with the generated terms written into the header and the prefixes declared.
fn apply(text: &str, facts: &Facts) -> Result<String, String> {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let start = lines
        .iter()
        .position(|l| l.starts_with('<') && l.contains("> a owl:Ontology"))
        .ok_or("no owl:Ontology header")?;
    // The terms go after the version lines: every header line before them ends with `;`, so the
    // statement stays well formed whatever follows (the label, the comment, the imports).
    let mut end = start + 1;
    while lines[end].starts_with("    owl:versionIRI ")
        || lines[end].starts_with("    owl:versionInfo ")
        || lines[end].starts_with("    dcterms:license ")
    {
        end += 1;
    }
    let mut terms = vec![
        format!("    dcterms:source <{}> ;", facts.source),
        format!("    dcterms:modified \"{}\"^^xsd:date ;", facts.modified),
    ];
    for old in &facts.replaces {
        terms.push(format!("    dcterms:replaces <{old}> ;"));
    }
    terms.push(format!(
        "    prov:wasDerivedFrom <{COMMIT_BASE}{}> ;",
        facts.derived
    ));
    for (offset, term) in terms.into_iter().enumerate() {
        lines.insert(end + offset, term);
    }
    for (prefix, name) in [
        (DCTERMS_PREFIX, "dcterms:"),
        (PROV_PREFIX, "prov:"),
        (XSD_PREFIX, "xsd:"),
    ] {
        if !lines
            .iter()
            .any(|l| l.starts_with(&format!("@prefix {name} ")))
        {
            let last = lines
                .iter()
                .rposition(|l| l.starts_with("@prefix "))
                .ok_or("no @prefix declarations")?;
            lines.insert(last + 1, prefix.to_string());
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tempdir::Tree;

    const MODULE: &str = "@prefix owl: <http://www.w3.org/2002/07/owl#> .\n\
<https://knuckles-team.github.io/ontology/demo> a owl:Ontology ;\n\
    owl:versionIRI <https://knuckles-team.github.io/ontology/demo/v1> ;\n\
    owl:versionInfo \"1\" .\n\
\n\
:Thing a owl:Class .\n";

    const CURATED: &str = "[replaces]\n\"https://knuckles-team.github.io/ontology/demo\" = [\"http://old.example/demo\"]\n";

    fn run_git(root: &Path, date: &str, args: &[&str]) {
        let status = Command::new("git")
            .current_dir(root)
            .env("GIT_AUTHOR_DATE", format!("{date}T12:00:00Z"))
            .env("GIT_COMMITTER_DATE", format!("{date}T12:00:00Z"))
            .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
            .args(args)
            .status()
            .expect("git runs");
        assert!(status.success(), "git {args:?}");
    }

    fn repo() -> Tree {
        let tree = Tree::new(&[
            (&format!("{ONTOLOGY_DIR}/demo-v1.ttl"), MODULE),
            (REPLACES, CURATED),
        ]);
        run_git(tree.path(), "2020-01-01", &["init", "-q"]);
        run_git(tree.path(), "2020-01-01", &["add", "--", "."]);
        run_git(tree.path(), "2020-01-01", &["commit", "-q", "-m", "seed"]);
        tree
    }

    // spec: MEDULLA-TYPED-PACKS-R818
    #[test]
    fn output_carries_source_date_origin_and_curated_replaced_iri() {
        let tree = repo();
        let out = tree.path().join("out");
        run(tree.path(), &["--out".into(), out.to_string_lossy().into()]).unwrap();
        let text = fs::read_to_string(out.join("demo-v1.ttl")).unwrap();
        assert!(text.contains("dcterms:source <https://github.com/Knuckles-Team/medulla/blob/main/crates/medulla-core/ontology/demo-v1.ttl> ;"));
        assert!(text.contains("dcterms:modified \"2020-01-01\"^^xsd:date ;"));
        assert!(text.contains("dcterms:replaces <http://old.example/demo> ;"));
        let sha = git(tree.path(), &["rev-parse", "HEAD"]).unwrap();
        assert!(text.contains(&format!("prov:wasDerivedFrom <{COMMIT_BASE}{sha}> ;")));
        // The committed source is untouched.
        assert_eq!(
            fs::read_to_string(tree.path().join(ONTOLOGY_DIR).join("demo-v1.ttl")).unwrap(),
            MODULE
        );
        check(tree.path()).unwrap();
    }

    // spec: MEDULLA-TYPED-PACKS-R818
    #[test]
    fn a_committed_generated_term_fails_the_gate() {
        let tree = repo();
        let path = tree.path().join(ONTOLOGY_DIR).join("demo-v1.ttl");
        let edited = MODULE.replace(
            "owl:versionInfo \"1\" .",
            "    owl:versionInfo \"1\" ;\n    dcterms:modified \"2020-01-01\" .",
        );
        fs::write(&path, edited).unwrap();
        let err = check(tree.path()).unwrap_err();
        assert!(err.contains("demo-v1.ttl"), "{err}");
    }

    // spec: MEDULLA-TYPED-PACKS-R818
    #[test]
    fn every_module_records_source_and_lineage() {
        // The real tree: every bundled module gets every term, and two generations are
        // byte-equal. A tree with no history (a source archive) has nothing to derive from.
        let root = crate::workspace_root();
        if !root.join(".git").exists() {
            return;
        }
        check(&root).unwrap();
        let generated = generate(&root).unwrap();
        // The floor is the bundled-module census, not a target: every `*-v1.ttl` under
        // crates/medulla-core/ontology carrying an owl:Ontology header. The census is
        // 56 on this tree (2026-12-07, origin/main 8d9d6c4ad4; reproduce with
        // `ls crates/medulla-core/ontology/*-v1.ttl | wc -l`). The former floor of 58
        // was written in 07315dbe2f against a 56-module tree and never held on any
        // tree; no spec row demands it (MEDULLA-TYPED-PACKS-R818 asks that every
        // bundled module record its source and lineage, with no count). The floor's
        // job is to fail closed when the generated set shrinks -- a module that loses
        // its file or its header drops out of `module_files` and below the floor --
        // and a floor passes as the bundled set grows.
        assert!(
            generated.len() >= 56,
            "every bundled module is generated, found {}",
            generated.len()
        );
        assert!(generated.iter().any(|(f, t)| f == "infrastructure-v1.ttl"
            && t.contains("dcterms:replaces <http://agent-utilities.dev/ontology> ;")));
    }
}
