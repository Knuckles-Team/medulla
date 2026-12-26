//! `cargo xtask crate-manifests`: every crate manifest is truthful.
//!
//! The wheel and the server binary are the release artifacts, and neither is a crate upload, so
//! every member says `publish = false`. No manifest names a placeholder author, and each
//! description says in a sentence what the crate is for. The check lists every violation; there
//! is no allow-list, no baseline and no override.

use crate::workspace_members::{self, Member};
use std::path::Path;

pub const NAME: &str = "crate-manifests";
pub const SUMMARY: &str =
    "every crate is unpublished, names no placeholder author and describes its own job";

/// The fewest words that say what a crate is for.
const DESCRIPTION_WORDS: usize = 4;

fn findings(member: &Member) -> Vec<String> {
    let name = &member.name;
    let mut found = Vec::new();
    if member.publishable {
        found.push(format!(
            "CRATE_PUBLISHABLE: {name}: set `publish = false`; no crate of this workspace is uploaded"
        ));
    }
    for author in &member.authors {
        if author.contains("example.") || author.contains(".invalid") {
            found.push(format!(
                "CRATE_AUTHOR_PLACEHOLDER: {name}: `{author}` is nobody; remove the `authors` key"
            ));
        }
    }
    if member.description.split_whitespace().count() < DESCRIPTION_WORDS {
        found.push(format!(
            "CRATE_DESCRIPTION_MISSING: {name}: say in one sentence what the crate is for"
        ));
    }
    found
}

fn check(members: &[Member]) -> Result<usize, String> {
    workspace_members::verdict(members.len(), members.iter().flat_map(findings).collect())
}

pub fn run(root: &Path, _args: &[String]) -> Result<(), String> {
    let checked = check(&workspace_members::read(root)?)?;
    println!("{NAME}: PASS: {checked} manifest(s) are truthful");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(name: &str) -> Member {
        Member {
            name: name.to_owned(),
            description: "Keeps the widgets of a store.".to_owned(),
            ..Member::default()
        }
    }

    // spec: MEDULLA-CONTRACT-R085.2
    #[test]
    fn a_manifest_without_publish_false_fails_with_crate_publishable() {
        let good = manifest("medulla-good");
        let open = Member {
            publishable: true,
            ..manifest("medulla-open")
        };
        let told = check(&[good.clone(), open]).unwrap_err();
        assert!(told.contains("CRATE_PUBLISHABLE: medulla-open"), "{told}");
        assert!(!told.contains("medulla-good"), "{told}");
        assert_eq!(check(&[good]), Ok(1));
        assert!(check(&[]).unwrap_err().starts_with("CANNOT RUN"));
    }

    // spec: MEDULLA-CONTRACT-R085.2
    #[test]
    fn a_placeholder_author_and_a_short_description_fail() {
        let nobody = Member {
            authors: vec!["Maintainers <maintainers@example.invalid>".to_owned()],
            ..manifest("medulla-nobody")
        };
        let short = Member {
            description: "x y z".to_owned(),
            ..manifest("medulla-short")
        };
        let silent = Member {
            description: String::new(),
            ..manifest("medulla-silent")
        };
        let told = check(&[nobody, short, silent]).unwrap_err();
        for line in [
            "CRATE_AUTHOR_PLACEHOLDER: medulla-nobody",
            "CRATE_DESCRIPTION_MISSING: medulla-short",
            "CRATE_DESCRIPTION_MISSING: medulla-silent",
        ] {
            assert!(told.contains(line), "{line} in {told}");
        }
    }

    // spec: MEDULLA-CONTRACT-R085.2
    #[test]
    fn crate_manifests_hold_for_this_repository() {
        let members = workspace_members::read(&crate::workspace_root()).expect("members");
        check(&members).expect("every manifest is truthful");
    }
}
