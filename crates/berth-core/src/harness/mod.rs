//! Harness catalog: MCP servers and skills shared across agent harnesses.
//!
//! All file writers in this module back up existing files first, keep bounded
//! retention, and are careful never to expose secrets in view models.

use crate::agents::CoreResult;
use crate::db::AppDatabase;
use crate::environment::HostEnvironment;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub mod backup;
pub mod mask;
pub mod mcp;
pub mod skills;

pub use backup::HarnessBackup;
pub use mask::{MCPMask, McpMask, mask_json};
pub use mcp::{
    McpCatalogView, McpImportResult, McpScope, McpServerView, McpVariantView, UnmanagedMcpView,
    ensure_ultracontext_defaults, ensure_ultracontext_server, mcp_catalog, mcp_import, mcp_set_enabled,
};
pub use skills::{
    BrokenSkillLinkView, ManagedSkillView, SkillCatalogView, SkillMigrationPreview,
    SkillMigrationPreviewItem, SkillMigrationResult, SkillSourceView, UnmanagedSkillView,
    apply_required_skill_defaults, register_builtins, skill_set_enabled, skills_catalog, skills_migrate, skills_migrate_preview,
    skills_root,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HarnessApp {
    ClaudeCode,
    Codex,
    #[serde(rename = "opencode", alias = "open-code")]
    OpenCode,
    Zcode,
    Antigravity,
    Cursor,
}

impl HarnessApp {
    pub const ALL: [HarnessApp; 6] = [
        HarnessApp::ClaudeCode,
        HarnessApp::Codex,
        HarnessApp::OpenCode,
        HarnessApp::Zcode,
        HarnessApp::Antigravity,
        HarnessApp::Cursor,
    ];

    pub fn all() -> &'static [HarnessApp] {
        &Self::ALL
    }

    pub fn raw(self) -> &'static str {
        match self {
            HarnessApp::ClaudeCode => "claude-code",
            HarnessApp::Codex => "codex",
            HarnessApp::OpenCode => "opencode",
            HarnessApp::Zcode => "zcode",
            HarnessApp::Antigravity => "antigravity",
            HarnessApp::Cursor => "cursor",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            HarnessApp::ClaudeCode => "Claude Code",
            HarnessApp::Codex => "Codex",
            HarnessApp::OpenCode => "OpenCode",
            HarnessApp::Zcode => "ZCode",
            HarnessApp::Antigravity => "Antigravity",
            HarnessApp::Cursor => "Cursor",
        }
    }

    pub fn from_raw(value: &str) -> Option<HarnessApp> {
        match value {
            "claude-code" => Some(HarnessApp::ClaudeCode),
            "codex" => Some(HarnessApp::Codex),
            "opencode" | "open-code" => Some(HarnessApp::OpenCode),
            "zcode" => Some(HarnessApp::Zcode),
            "antigravity" => Some(HarnessApp::Antigravity),
            "cursor" => Some(HarnessApp::Cursor),
            _ => None,
        }
    }

    pub fn order(self) -> usize {
        match self {
            HarnessApp::ClaudeCode => 0,
            HarnessApp::Codex => 1,
            HarnessApp::OpenCode => 2,
            HarnessApp::Zcode => 3,
            HarnessApp::Antigravity => 4,
            HarnessApp::Cursor => 5,
        }
    }
}

impl std::fmt::Display for HarnessApp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.raw())
    }
}

/// Detects whether a harness is present on this Mac without creating any files or directories.
pub struct HarnessEnvironment;

impl HarnessEnvironment {
    pub fn is_installed(app: HarnessApp, env: &HostEnvironment) -> bool {
        let home = &env.home_directory;
        match app {
            HarnessApp::ClaudeCode => {
                home.join(".claude").is_dir() || home.join(".claude.json").exists()
            }
            HarnessApp::Codex => home.join(".codex").is_dir(),
            HarnessApp::OpenCode => {
                if let Some(xdg) = env.directory_for_variable("XDG_CONFIG_HOME") {
                    if xdg.join("opencode").is_dir() {
                        return true;
                    }
                }
                if home.join(".config/opencode").is_dir() {
                    return true;
                }
                if home.join(".local/share/opencode").is_dir() {
                    return true;
                }
                if let Some(xdg_data) = env.directory_for_variable("XDG_DATA_HOME") {
                    if xdg_data.join("opencode").is_dir() {
                        return true;
                    }
                }
                false
            }
            HarnessApp::Zcode => home.join(".zcode").is_dir(),
            HarnessApp::Antigravity => {
                home.join(".gemini/antigravity").is_dir() || home.join(".gemini/config").is_dir()
            }
            HarnessApp::Cursor => home.join(".cursor").is_dir(),
        }
    }

    pub fn installed(env: &HostEnvironment) -> Vec<HarnessApp> {
        HarnessApp::ALL
            .into_iter()
            .filter(|app| Self::is_installed(*app, env))
            .collect()
    }
}

/// OpenCode's configuration directory. Honors `XDG_CONFIG_HOME` when present.
pub(crate) fn opencode_config_dir(env: &HostEnvironment) -> PathBuf {
    let home_candidate = env.home_directory.join(".config/opencode");
    if let Some(xdg) = env.directory_for_variable("XDG_CONFIG_HOME") {
        let xdg_candidate = xdg.join("opencode");
        if xdg_candidate.is_dir() || !home_candidate.is_dir() {
            return xdg_candidate;
        }
        return home_candidate;
    }
    home_candidate
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportFailure {
    pub name: String,
    pub message: String,
}

pub(crate) fn path_string(path: &Path) -> String {
    path.to_string_lossy().to_string()
}

pub(crate) fn ensure_schema(db: &AppDatabase) -> CoreResult<()> {
    db.with_conn(|conn| {
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS mcp_server (
                id TEXT PRIMARY KEY NOT NULL,
                name TEXT NOT NULL UNIQUE,
                transport TEXT NOT NULL,
                command TEXT,
                url TEXT,
                configJSON TEXT NOT NULL,
                enabledJSON TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS mcp_server_variant (
                server_id TEXT NOT NULL,
                harness TEXT NOT NULL,
                scope TEXT NOT NULL,
                project_path TEXT NOT NULL DEFAULT '',
                config_json TEXT NOT NULL,
                PRIMARY KEY (server_id, harness, scope, project_path)
            );
            CREATE TABLE IF NOT EXISTS skill (
                id TEXT PRIMARY KEY NOT NULL,
                name TEXT NOT NULL UNIQUE,
                version TEXT NOT NULL,
                enabledJSON TEXT NOT NULL
            );
            "#,
        )?;
        Ok(())
    })
}

/// Applies all required default catalog entries for UltraContext.
pub fn ensure_required_defaults(
    db: &AppDatabase,
    env: &HostEnvironment,
) -> CoreResult<()> {
    ensure_ultracontext_defaults(db, env)?;
    apply_required_skill_defaults(db, env)?;
    Ok(())
}
