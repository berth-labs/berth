use crate::environment::HostEnvironment;
use crate::migration::process_detector::{find_executable, run_command};
use serde_json::Value;
use std::collections::BTreeSet;
use std::time::Duration;

/// Asks the running OpenCode service which sessions it can see, using OpenCode's own read-only API.
/// Returns `None` when no service is running. This never starts the service, because starting it
/// would be a side effect of verification.
pub struct OpenCodeVisibility;

impl OpenCodeVisibility {
    pub fn visible_session_ids(environment: &HostEnvironment) -> Option<BTreeSet<String>> {
        let extra = vec![environment.home_directory.join(".opencode/bin")];
        let executable = find_executable("opencode", environment, &extra)?;

        let status = run_command(&executable, &["service", "status"], Duration::from_secs(5)).ok()?;
        if status.exit_code != 0 || !status.stdout.contains("http") {
            return None;
        }

        let response = run_command(
            &executable,
            &["api", "get", "/api/session"],
            Duration::from_secs(20),
        )
        .ok()?;
        if response.exit_code != 0 {
            return None;
        }

        let parsed: Value = serde_json::from_str(&response.stdout).ok()?;
        let items = parsed.get("data")?.as_array()?;
        let ids = items
            .iter()
            .filter_map(|item| item.get("id").and_then(Value::as_str).map(str::to_string))
            .collect::<BTreeSet<String>>();
        Some(ids)
    }
}
