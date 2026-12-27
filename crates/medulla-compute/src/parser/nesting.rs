//! How deep the syntax tree of a source file may be (MEDULLA-FEDERATED-QUERY-R769.8).
//!
//! The extractors follow a tree by calling themselves, so a file with a million brackets, or one
//! expression of a million terms, would end the thread that reads it. Such a file is refused by
//! name before an extractor sees its tree.

use tree_sitter::Tree;

/// Most levels of the syntax tree of one file.
const MAX_TREE_LEVELS: u32 = 1_000;

/// Refuse a tree of more levels than the extractors follow.
pub(crate) fn admit(tree: &Tree) -> Result<(), String> {
    let mut at = tree.walk();
    loop {
        if at.depth() > MAX_TREE_LEVELS {
            return Err(format!(
                "the syntax tree of the file has more than {MAX_TREE_LEVELS} levels"
            ));
        }
        if at.goto_first_child() {
            continue;
        }
        while !at.goto_next_sibling() {
            if !at.goto_parent() {
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::ast::parser::SourceLanguage;

    // spec: MEDULLA-FEDERATED-QUERY-R769.8
    #[test]
    fn a_file_of_too_many_levels_is_refused_by_name() {
        let sum = |terms: usize| format!("x = 1{}\n", " + 1".repeat(terms));
        let parse = |source: &str| super::super::tree_sitter::parse_file("a.py", source.as_bytes());
        assert!(parse(&sum(900)).is_ok());
        for source in [
            sum(1_000),
            sum(200_000),
            "[".repeat(2_000) + &"]".repeat(2_000),
        ] {
            let refused = parse(&source).err().expect("the file is refused");
            assert!(refused.contains("1000 levels"), "{refused}");
            let read = crate::ast::parser::parse_file(&source, "a.py", SourceLanguage::Python);
            assert_eq!(read.errors, [refused]);
        }
    }
}
