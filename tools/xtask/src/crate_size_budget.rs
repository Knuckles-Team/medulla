//! `cargo xtask crate-size-budget`: no workspace crate holds more than 15,000 lines of Rust.
//!
//! A cold build compiles one crate as one unit, so a very large crate serializes the build.
//! The check counts the physical lines (`wc -l` semantics) of every `.rs` file under each
//! workspace member's `src/` and fails listing every member above the budget, with its count
//! and its largest module. Tests under `tests/`, `benches/` and `examples/` are not counted,
//! and `vendor/` is not a member. A crate without an item is refused too: a crate is created with
//! its first code. There is no allow-list, no baseline and no override.

use crate::workspace_members;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

pub const NAME: &str = "crate-size-budget";
pub const SUMMARY: &str = "no workspace crate holds more than 15,000 lines of Rust under src/";

/// The most physical lines of Rust a crate may hold under `src/`.
pub const BUDGET_LINES: u64 = 15_000;

/// One member's size and its largest module.
pub struct Count {
    pub name: String,
    pub lines: u64,
    pub largest_module: String,
    pub largest_lines: u64,
}

/// Counts the newline-terminated lines of every `.rs` file under `dir`.
pub fn count_lines(dir: &Path) -> (u64, String, u64) {
    let mut total = 0;
    let mut largest = (String::new(), 0);
    for entry in WalkDir::new(dir).into_iter().filter_map(Result::ok) {
        let path = entry.path();
        if !entry.file_type().is_file() || path.extension().is_none_or(|e| e != "rs") {
            continue;
        }
        let Ok(bytes) = std::fs::read(path) else {
            continue;
        };
        let lines = bytes.iter().filter(|b| **b == b'\n').count() as u64;
        total += lines;
        if lines > largest.1 {
            let rel = path.strip_prefix(dir).unwrap_or(path);
            largest = (rel.display().to_string(), lines);
        }
    }
    (total, largest.0, largest.1)
}

/// The members above the budget, largest first.
pub fn over_budget(counts: &[Count]) -> Vec<&Count> {
    let mut over: Vec<&Count> = counts.iter().filter(|c| c.lines > BUDGET_LINES).collect();
    over.sort_by(|a, b| b.lines.cmp(&a.lines).then_with(|| a.name.cmp(&b.name)));
    over
}

fn members(root: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let members = workspace_members::read(root)?.into_iter();
    Ok(members.map(|m| (m.name, m.dir.join("src"))).collect())
}

/// The package `.config/hakari.toml` generates, which holds dependencies and no code.
fn generated_package(root: &Path) -> Option<String> {
    let text = std::fs::read_to_string(root.join(".config/hakari.toml")).ok()?;
    let config: toml_edit::DocumentMut = text.parse().ok()?;
    Some(config.get("hakari-package")?.as_str()?.to_owned())
}

/// Whether some source file of the crate holds an item; a file that does not parse counts as code.
fn holds_code(src: &Path) -> bool {
    // A crate of integration tests has them beside its `src`.
    let dirs = [src.to_path_buf(), src.with_file_name("tests")];
    dirs.iter()
        .flat_map(|dir| WalkDir::new(dir).sort_by_file_name())
        .filter_map(Result::ok)
        .filter(|entry| entry.path().extension().is_some_and(|e| e == "rs"))
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .any(|text| syn::parse_file(&text).map_or(true, |file| !file.items.is_empty()))
}

/// The members that hold attributes and comments only (MEDULLA-CONTRACT-R085.6).
fn check_empty(members: &[(String, PathBuf)], generated: Option<&str>) -> Result<(), String> {
    let mut empty = Vec::new();
    for (name, src) in members {
        if !src.is_dir() {
            return Err(format!("CANNOT RUN: {name} has no source directory"));
        }
        if generated != Some(name) && !holds_code(src) {
            empty.push(format!(
                "  CRATE_EMPTY: {name}: a crate is created with its first code; delete it"
            ));
        }
    }
    if empty.is_empty() {
        Ok(())
    } else {
        Err(empty.join("\n"))
    }
}

/// Checks the given `(crate name, src dir)` members against the budget.
fn check(members: &[(String, PathBuf)]) -> Result<usize, String> {
    if members.is_empty() {
        return Err("CANNOT RUN: the workspace lists no members".to_owned());
    }
    let counts: Vec<Count> = members
        .iter()
        .map(|(name, src)| {
            let (lines, largest_module, largest_lines) = count_lines(src);
            Count {
                name: name.clone(),
                lines,
                largest_module,
                largest_lines,
            }
        })
        .collect();
    let over = over_budget(&counts);
    if over.is_empty() {
        return Ok(counts.len());
    }
    let mut report = format!(
        "  CRATE_OVER_BUDGET: {} of {} crate(s) hold more than {BUDGET_LINES} lines under src/:",
        over.len(),
        counts.len()
    );
    for c in over {
        report.push_str(&format!(
            "\n  {}: {} lines; largest module {} ({} lines)",
            c.name, c.lines, c.largest_module, c.largest_lines
        ));
    }
    Err(report)
}

pub fn run(root: &Path, _args: &[String]) -> Result<(), String> {
    let members = members(root)?;
    let checked = check(&members)?;
    check_empty(&members, generated_package(root).as_deref())?;
    println!("crate-size-budget: PASS: {checked} crate(s) hold at most {BUDGET_LINES} lines");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tempdir::Tree;

    fn lines(n: usize) -> String {
        "x\n".repeat(n)
    }

    // spec: MEDULLA-CONTRACT-R067.1
    // spec: MEDULLA-CONTRACT-R077.1
    #[test]
    fn a_crate_of_15001_lines_fails_and_15000_passes() {
        let big = lines(15_001);
        let exact = lines(15_000);
        let tree = Tree::new(&[
            ("big/src/lib.rs", &big),
            ("exact/src/lib.rs", &exact),
            // Not counted: tests, benches and examples sit outside src/.
            ("exact/tests/huge.rs", &big),
            ("exact/benches/huge.rs", &big),
        ]);
        let (total, _, _) = count_lines(&tree.path().join("exact/src"));
        assert_eq!(total, 15_000);
        let members = vec![
            ("big".to_owned(), tree.path().join("big/src")),
            ("exact".to_owned(), tree.path().join("exact/src")),
        ];
        let err = check(&members).expect_err("15,001 lines is over the budget");
        assert!(err.contains("CRATE_OVER_BUDGET"), "{err}");
        assert!(err.contains("big: 15001 lines"), "{err}");
        assert!(err.contains("lib.rs"), "{err}");
        assert!(!err.contains("exact:"), "{err}");
        assert_eq!(check(&members[1..]).expect("15,000 lines passes"), 1);
    }

    // spec: MEDULLA-CONTRACT-R067
    // spec: MEDULLA-CONTRACT-R067.14
    #[test]
    fn crate_size_budget_holds_for_this_repository() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .expect("tools/xtask sits two levels below the workspace root");
        let members = members(root).expect("the workspace lists its members");
        check(&members).expect("every workspace crate holds at most 15,000 lines");
        let registered = crate::CHECKS
            .iter()
            .find(|c| c.name == NAME)
            .expect("crate-size-budget is a registered check");
        assert!(!registered.standalone, "`cargo xtask checks` must run it");
    }

    #[test]
    fn counts_every_rs_file_under_src_and_names_the_largest() {
        let a = lines(3);
        let b = lines(5);
        let tree = Tree::new(&[
            ("c/src/lib.rs", &a),
            ("c/src/sub/deep.rs", &b),
            ("c/src/notes.txt", &b),
        ]);
        let (total, largest, n) = count_lines(&tree.path().join("c/src"));
        assert_eq!((total, n), (8, 5));
        assert!(largest.ends_with("deep.rs"), "{largest}");
    }

    // spec: MEDULLA-CONTRACT-R085.6
    #[test]
    fn a_crate_with_no_item_fails_with_crate_empty() {
        let tree = Tree::new(&[
            ("empty/src/lib.rs", "//! doc\n#![forbid(unsafe_code)]\n"),
            ("real/src/lib.rs", "pub fn x() {}\n"),
            ("split/src/lib.rs", "//! doc\n"),
            ("split/src/other.rs", "const X: u8 = 1;\n"),
            ("proof/src/lib.rs", "//! doc\n"),
            ("proof/tests/one.rs", "fn x() {}\n"),
            ("hack/src/lib.rs", ""),
            (".config/hakari.toml", "hakari-package = \"hack\"\n"),
        ]);
        let of = |name: &str| (name.to_owned(), tree.path().join(name).join("src"));
        let generated = generated_package(tree.path());
        let all = ["empty", "real", "split", "proof", "hack"].map(of);
        let err = check_empty(&all, generated.as_deref()).unwrap_err();
        assert!(err.contains("CRATE_EMPTY: empty:"), "{err}");
        assert_eq!(err.lines().count(), 1, "{err}");
        assert_eq!(check_empty(&all[1..], generated.as_deref()), Ok(()));
        let gone = check_empty(&[of("gone")], None).unwrap_err();
        assert!(gone.starts_with("CANNOT RUN"), "{gone}");
    }

    // spec: MEDULLA-CONTRACT-R085.6
    #[test]
    fn the_repository_has_no_empty_crate() {
        let root = crate::workspace_root();
        let members = members(&root).expect("the workspace lists its members");
        check_empty(&members, generated_package(&root).as_deref()).expect("every crate holds code");
    }

    #[test]
    fn an_empty_member_list_cannot_pass() {
        assert!(check(&[]).is_err());
    }
}
