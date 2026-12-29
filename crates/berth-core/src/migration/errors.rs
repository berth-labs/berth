use crate::agents::CoreError;
use std::fmt::Display;

pub(crate) fn plan_stale(detail: impl AsRef<str>) -> CoreError {
    CoreError::msg(format!(
        "The plan is out of date. {} Plan again before running.",
        detail.as_ref()
    ))
}

pub(crate) fn plan_blocked(reasons: &[String]) -> CoreError {
    let messages: Vec<String> = if reasons.is_empty() {
        vec!["Nothing to migrate.".to_string()]
    } else {
        reasons.to_vec()
    };
    CoreError::msg(format!("The migration is blocked: {}", messages.join(" ")))
}

pub(crate) fn backup_failed(detail: impl AsRef<str>) -> CoreError {
    CoreError::msg(format!("Backup failed; nothing was written. {}", detail.as_ref()))
}

pub(crate) fn backup_not_found() -> CoreError {
    CoreError::msg("The backup file is missing.")
}

pub(crate) fn open_code_running(processes: &[String]) -> CoreError {
    CoreError::msg(format!(
        "OpenCode appears to be running ({}). Close it before restoring a backup.",
        processes.join(", ")
    ))
}

pub(crate) fn destination_running(agent_display: &str, processes: &[String]) -> CoreError {
    CoreError::msg(format!(
        "{} appears to be running ({}). Close it before restoring a backup.",
        agent_display,
        processes.join(", ")
    ))
}

pub(crate) fn restore_refused(detail: impl AsRef<str>) -> CoreError {
    CoreError::msg(format!("Restore refused. {}", detail.as_ref()))
}

pub(crate) fn destination_missing(path: impl Display) -> CoreError {
    CoreError::msg(format!("The destination store was not found at {path}."))
}

pub(crate) fn writer_not_ready(detail: impl AsRef<str>) -> CoreError {
    CoreError::msg(detail.as_ref().to_string())
}
