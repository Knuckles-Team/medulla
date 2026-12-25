//! Reading one scalar out of a `SKILL.md` front matter (rule G9's restricted
//! subset: `key: scalar` lines between two `---` fences).
//!
//! Validation of the whole block is `validation::valid_skill_frontmatter`;
//! this only reads a value from a block that has passed it.

/// The front-matter block of a `SKILL.md`, without its fences.
fn block(body: &[u8]) -> Option<&str> {
    let text = std::str::from_utf8(body).ok()?;
    let rest = text
        .strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))?;
    let end = rest.find("\n---\n").or_else(|| rest.find("\r\n---\r\n"))?;
    Some(&rest[..end])
}

/// The whitespace-collapsed value of top-level `key`, when present and
/// non-empty.
pub fn front_matter_value(body: &[u8], key: &str) -> Option<String> {
    block(body)?.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        (name.trim() == key)
            .then(|| {
                value
                    .trim()
                    .trim_matches(&['\'', '"'][..])
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .filter(|value| !value.is_empty())
    })
}

/// Whether the block holds an anchor, an alias, a tag, a flow mapping or a document marker
/// (MEDULLA-TYPED-PACKS-R029). Such a marker is one only where a YAML node starts: at a key, a
/// sequence item or a value. The same characters inside a scalar are its text
/// (`description: Use the demo_* tools & more!`). A flow sequence and a quoted key can hold
/// nodes at any place, so there every one of the characters is refused.
pub(super) fn has_expansion_marker(front: &str) -> bool {
    const MARKERS: [char; 5] = ['&', '*', '!', '{', '}'];
    let mut scalar_column = None;
    let mut open_sequence = false;
    for line in front.lines() {
        let text = line.trim_start();
        if text.is_empty() {
            continue;
        }
        let mut column = line.len() - text.len();
        if open_sequence {
            if line.contains(MARKERS) {
                return true;
            }
            open_sequence = !line.contains(']');
            continue;
        }
        // Lines deeper than a node with a scalar value continue that scalar.
        if scalar_column.is_some_and(|scalar| column > scalar) {
            continue;
        }
        scalar_column = None;
        if text.starts_with('#') {
            continue;
        }
        if column == 0 && matches!(text.split_whitespace().next(), Some("---" | "...")) {
            return true;
        }
        let mut node = text;
        while let Some(rest) = node
            .strip_prefix(['-', '?'])
            .filter(|rest| rest.starts_with(char::is_whitespace))
        {
            let inner = rest.trim_start();
            if inner.is_empty() {
                break;
            }
            // `- text` continues below the dash; `- key: value` below its key.
            if separator(inner).is_some() {
                column += node.len() - inner.len();
            }
            node = inner;
        }
        if node.starts_with(MARKERS) || node.starts_with(['"', '\'']) && node.contains(MARKERS) {
            return true;
        }
        let value = match separator(node) {
            Some(at) => node[at + 1..].trim(),
            None => node,
        };
        if value.starts_with(MARKERS) {
            return true;
        }
        if value.starts_with('[') {
            if value.contains(MARKERS) {
                return true;
            }
            open_sequence = !value.contains(']');
        } else if !value.is_empty() && !value.starts_with('#') {
            scalar_column = Some(column);
        }
    }
    false
}

/// The place of the `:` that ends a mapping key: the first one before white space or the line end.
fn separator(node: &str) -> Option<usize> {
    node.match_indices(':').map(|(at, _)| at).find(|at| {
        node[at + 1..]
            .chars()
            .next()
            .is_none_or(char::is_whitespace)
    })
}

/// The skill types a `SKILL.md` may declare in its `skill_type` key.
pub const SKILL_TYPES: [&str; 4] = ["skill", "workflow", "graph", "mcp_skill"];

/// The declared skill type: `Ok(None)` when absent, `Err` when it names a
/// type outside [`SKILL_TYPES`].
pub(super) fn declared_skill_type(body: &[u8]) -> Result<Option<&'static str>, ()> {
    match front_matter_value(body, "skill_type") {
        None => Ok(None),
        Some(value) => SKILL_TYPES
            .iter()
            .copied()
            .find(|known| *known == value)
            .map(Some)
            .ok_or(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SKILL: &[u8] =
        b"---\nname: demo\ndescription:  A   demo skill.\nskill_type: workflow\n---\n# Demo\n";

    #[test]
    fn values_are_read_from_the_front_matter_only() {
        assert_eq!(
            front_matter_value(SKILL, "description").as_deref(),
            Some("A demo skill.")
        );
        assert_eq!(front_matter_value(SKILL, "missing"), None);
        assert_eq!(front_matter_value(b"# no front matter\n", "name"), None);
    }

    // spec: MEDULLA-TYPED-PACKS-R029
    #[test]
    fn marker_characters_inside_a_scalar_are_text() {
        for front in [
            "name: demo\ndescription: The demo_* tools & more! See {id}.",
            "description: \"*Bold* {x}\"",
            "description: >-\n  *Bold* text\n  & more: !x\nname: demo",
            "description: first line\n  *second* line",
            "metadata:\n  note: a & b\n  tags:\n    - a*b\n    - c",
            "tags: [a, b]",
            "# a comment with & and *\nname: demo",
        ] {
            assert!(!has_expansion_marker(front), "{front}");
        }
    }

    // spec: MEDULLA-TYPED-PACKS-R029
    #[test]
    fn a_marker_where_a_node_starts_is_found() {
        for front in [
            "description: &shared text",
            "description: *shared",
            "description: !!str text",
            "description: {a: b}",
            "description:\n  &shared text",
            "&key name: demo",
            "<<: *base",
            "a:b: &x text",
            "\"a: b\": &x text",
            "metadata:\n  note: &n text",
            "metadata: # comment\n  note: *n",
            "tags:\n  - &t one",
            "tags:\n  - *t",
            "list:\n  - a: text\n    b: &x text",
            "list:\n  - - &x text",
            "? &k name",
            "tags: [a, &t b]",
            "tags: [a,\n  *t]",
            "description: |\n  text\nnote: *n",
            "name: demo\n---",
            "name: demo\n--- &x text",
            "...",
        ] {
            assert!(has_expansion_marker(front), "{front}");
        }
    }

    // spec: MEDULLA-TYPED-PACKS-R700.7
    #[test]
    fn the_skill_type_is_closed() {
        assert_eq!(declared_skill_type(SKILL), Ok(Some("workflow")));
        assert_eq!(
            declared_skill_type(b"---\nname: demo\ndescription: d\n---\n"),
            Ok(None)
        );
        assert_eq!(
            declared_skill_type(b"---\nname: demo\ndescription: d\nskill_type: macro\n---\n"),
            Err(())
        );
        // The legacy `type` key is not read.
        assert_eq!(
            declared_skill_type(b"---\nname: demo\ndescription: d\ntype: workflow\n---\n"),
            Ok(None)
        );
    }
}
