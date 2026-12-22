//! The name a blob is parsed under (CONCEPT:EH-280).
//!
//! A scoped index parses each unique blob once. Its symbols carry this name as their
//! `file_path`, because the bytes may sit at several repository paths.

const DIGEST_PREFIX: &str = "sha256:";
const UNIT_PREFIX: &str = "blob/";

/// `blob/<hex>.<suffix>`: the grammar table keys on the text after the last '.', so keeping
/// exactly that suffix classifies the unit like its path.
pub fn unit_name(digest: &str, path: &str) -> String {
    let hex = digest.trim_start_matches(DIGEST_PREFIX);
    let suffix = path.rsplit('.').next().unwrap_or(path);
    format!("{UNIT_PREFIX}{hex}.{suffix}")
}

/// The digest of the blob a [`unit_name`] names. `None` for a repository path.
pub fn unit_digest(unit: &str) -> Option<String> {
    let (hex, _suffix) = unit.strip_prefix(UNIT_PREFIX)?.split_once('.')?;
    let is_digest = hex.len() == 64 && hex.bytes().all(|byte| byte.is_ascii_hexdigit());
    is_digest.then(|| format!("{DIGEST_PREFIX}{hex}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_unit_name_gives_back_its_digest_and_a_repository_path_does_not() {
        let digest = format!("sha256:{}", "0a".repeat(32));
        assert_eq!(unit_digest(&unit_name(&digest, "src/a.py")), Some(digest));
        for path in ["src/a.py", "blob/notes.py", "blob/readme"] {
            assert_eq!(unit_digest(path), None, "{path}");
        }
    }
}
