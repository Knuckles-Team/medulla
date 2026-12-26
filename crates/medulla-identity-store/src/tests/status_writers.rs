//! Source scans proving every user status write goes through `transition_status`.

/// The census findings at `authority/tests.rs` and `rbac_elevation/ledger.rs` assign the
/// `status` of other types (a replay receipt and an elevation lease view); the user
/// status has one writer, `transition_status`, and it assigns the result of `apply`.
// spec: MEDULLA-IDENTITY-R721.3
#[test]
fn no_writer_sets_state_outside_apply() {
    let store = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/store");
    let mut assignments = Vec::new();
    for entry in std::fs::read_dir(&store).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|ext| ext != "rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let production = text.split("#[cfg(test)]").next().unwrap();
        for line in production.lines().map(str::trim) {
            if line.starts_with("//") {
                continue;
            }
            if line.contains(".status = ") {
                assignments.push((
                    path.file_name().unwrap().to_string_lossy().into_owned(),
                    line.to_string(),
                ));
            }
        }
    }
    assert_eq!(
        assignments,
        vec![("users.rs".to_string(), "user.status = status;".to_string())]
    );
    let users = std::fs::read_to_string(store.join("users.rs")).unwrap();
    assert!(users.contains(".apply(event, |guard| match guard {"));
}

// spec: MEDULLA-IDENTITY-R721.1

#[test]
fn no_write_bypasses_transition_status() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/store");
    let mut offenders = Vec::new();
    for entry in std::fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if name == "users.rs" {
            continue;
        }
        let writes = text
            .match_indices(".status =")
            .any(|(at, hit)| !text[at + hit.len()..].starts_with('='));
        if writes {
            offenders.push(name);
        }
    }
    assert!(
        offenders.is_empty(),
        "status written outside transition_status: {offenders:?}"
    );
}
