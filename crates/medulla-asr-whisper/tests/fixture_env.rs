//! Resolves the real-model fixture the way CI does: an exported
//! `MEDULLA_ASR_TEST_MODEL_PATH` / `MEDULLA_ASR_TEST_WAV_PATH` wins, and otherwise the pinned,
//! sha256-verified `scripts/fetch_whisper_test_fixture.sh` supplies both (CI appends its output
//! to the job environment). The tests never skip: a script that cannot supply a variable fails
//! the test with the reason.

use std::collections::HashMap;
use std::process::Command;
use std::sync::OnceLock;

static FETCHED: OnceLock<Result<HashMap<String, String>, String>> = OnceLock::new();

fn fetch() -> Result<HashMap<String, String>, String> {
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../scripts/fetch_whisper_test_fixture.sh");
    let output = Command::new("bash")
        .arg(&script)
        .output()
        .map_err(|error| format!("{} did not run: {error}", script.display()))?;
    if !output.status.success() {
        return Err(format!(
            "{} failed: {}",
            script.display(),
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect())
}

/// The value of the fixture variable `name`, from the environment or from the fetch script.
pub fn resolve(name: &str) -> String {
    if let Ok(value) = std::env::var(name) {
        return value;
    }
    FETCHED
        .get_or_init(fetch)
        .as_ref()
        .unwrap_or_else(|reason| panic!("{name} is not set and the fixture fetch failed: {reason}"))
        .get(name)
        .unwrap_or_else(|| panic!("{name} is not set and the fixture script does not print it"))
        .clone()
}
