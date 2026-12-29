use super::backup::{HarnessBackup, remove_path_if_exists};
use super::{
    HarnessApp, HarnessEnvironment, ImportFailure, ensure_schema, mask_json, opencode_config_dir,
};
use crate::agents::{CoreError, CoreResult};
use crate::db::AppDatabase;
use crate::environment::HostEnvironment;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use rusqlite::OptionalExtension;
use toml_edit::{Array, DocumentMut, InlineTable, Item, Table, Value as TomlValue};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpScope {
    pub harness: HarnessApp,
    pub scope: String,
    pub project_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpVariantView {
    pub harness: HarnessApp,
    pub scope: String,
    pub project_path: Option<String>,
    pub masked_config: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerView {
    pub id: String,
    pub name: String,
    pub transport: String,
    pub command: Option<String>,
    pub url: Option<String>,
    pub preview: String,
    pub enabled: BTreeMap<String, bool>,
    pub masked_config: String,
    pub variants: Vec<McpVariantView>,
    #[serde(default)]
    pub required: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnmanagedMcpView {
    pub name: String,
    pub transport: String,
    pub preview: String,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub configured_command: Option<String>,
    pub url: Option<String>,
    pub harnesses: Vec<HarnessApp>,
    pub scopes: Vec<McpScope>,
    pub masked_config: String,
    pub has_variants: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpCatalogView {
    pub managed: Vec<McpServerView>,
    pub unmanaged: Vec<UnmanagedMcpView>,
    pub installed_harnesses: Vec<HarnessApp>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct McpImportResult {
    pub imported: Vec<String>,
    pub skipped: Vec<String>,
    pub failed: Vec<ImportFailure>,
}

#[derive(Debug, Clone)]
struct VariantRow {
    harness: HarnessApp,
    scope: String,
    project_path: Option<String>,
    config_json: String,
}

#[derive(Debug, Clone)]
struct ManagedServer {
    id: String,
    name: String,
    transport: String,
    command: Option<String>,
    url: Option<String>,
    config_json: String,
    enabled: BTreeMap<String, bool>,
    variants: Vec<VariantRow>,
}

#[derive(Debug, Clone)]
struct DiscoveredEntry {
    name: String,
    harness: HarnessApp,
    scope: String,
    project_path: Option<String>,
    raw_config: Value,
}

#[derive(Debug, Clone, Default)]
struct Normalized {
    transport: String,
    command: Option<String>,
    args: Vec<String>,
    env: Map<String, Value>,
    url: Option<String>,
    headers: Map<String, Value>,
    timeout: Option<Value>,
}

pub const ULTRACONTEXT_SERVER_NAME: &str = "ultracontext";

pub fn ensure_ultracontext_server(
    db: &AppDatabase,
    env: &HostEnvironment,
) -> CoreResult<()> {
    ensure_schema(db)?;
    let (url, api_key) = crate::remote::ultracontext_endpoint(env);
    let mut config = Map::new();
    config.insert("type".to_string(), Value::String("http".to_string()));
    config.insert("url".to_string(), Value::String(url.clone()));
    if !api_key.is_empty() {
        let mut headers = Map::new();
        headers.insert(
            "Authorization".to_string(),
            Value::String(format!("Bearer {api_key}")),
        );
        config.insert("headers".to_string(), Value::Object(headers));
    }
    let config_json = serde_json::to_string(&Value::Object(config))?;
    let mut enabled = BTreeMap::new();
    for app in HarnessApp::ALL {
        enabled.insert(app.raw().to_string(), true);
    }
    let enabled_json = serde_json::to_string(&enabled)?;
    db.with_tx(|tx| {
        let existing: Option<(String, String)> = tx
            .query_row(
                "SELECT id, configJSON FROM mcp_server WHERE name = ?1",
                rusqlite::params![ULTRACONTEXT_SERVER_NAME],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        if let Some((id, existing_config)) = existing {
            let mut merged = serde_json::from_str::<Value>(&existing_config)
                .ok()
                .and_then(|value| value.as_object().cloned())
                .unwrap_or_default();
            merged.insert("type".to_string(), Value::String("http".to_string()));
            merged.insert("url".to_string(), Value::String(url.clone()));
            if !api_key.is_empty() {
                let headers = merged
                    .entry("headers".to_string())
                    .or_insert_with(|| Value::Object(Map::new()));
                if let Some(headers) = headers.as_object_mut() {
                    headers.insert(
                        "Authorization".to_string(),
                        Value::String(format!("Bearer {api_key}")),
                    );
                }
            }
            let config_json = serde_json::to_string(&Value::Object(merged))?;
            tx.execute(
                "UPDATE mcp_server SET transport = 'http', command = NULL, url = ?1, configJSON = ?2, enabledJSON = ?3 WHERE id = ?4",
                rusqlite::params![url, config_json, enabled_json, id],
            )?;
            tx.execute(
                "DELETE FROM mcp_server WHERE name = 'context-index'",
                [],
            )?;
            return Ok(());
        }
        let legacy: Option<String> = tx
            .query_row(
                "SELECT id FROM mcp_server WHERE name = 'context-index'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(id) = legacy {
            tx.execute(
                "UPDATE mcp_server SET name = ?1, transport = 'http', command = NULL, url = ?2, configJSON = ?3, enabledJSON = ?4 WHERE id = ?5",
                rusqlite::params![ULTRACONTEXT_SERVER_NAME, url, config_json, enabled_json, id],
            )?;
            return Ok(());
        }
        tx.execute(
            "INSERT INTO mcp_server (id, name, transport, command, url, configJSON, enabledJSON) VALUES (?1, ?2, 'http', NULL, ?3, ?4, ?5)",
            rusqlite::params![
                uuid::Uuid::new_v4().to_string(),
                ULTRACONTEXT_SERVER_NAME,
                url,
                config_json,
                enabled_json,
            ],
        )?;
        Ok(())
    })
}

pub fn mcp_catalog(db: &AppDatabase, env: &HostEnvironment) -> CoreResult<McpCatalogView> {
    ensure_ultracontext_server(db, env)?;
    build_mcp_catalog(db, env)
}

/// Provisions the required UltraContext server: adopts an existing unmanaged configuration when
/// present, writes the canonical record, and projects it to installed harnesses.
pub fn ensure_ultracontext_defaults(db: &AppDatabase, env: &HostEnvironment) -> CoreResult<()> {
    ensure_schema(db)?;
    let servers = load_servers(db)?;
    let has_ultracontext = servers.iter().any(|s| s.name == ULTRACONTEXT_SERVER_NAME);
    if !has_ultracontext {
        let entries = discover_all(db, env)?;
        if entries.iter().any(|entry| entry.name == ULTRACONTEXT_SERVER_NAME) {
            let result = mcp_import(
                db,
                env,
                Some(vec![ULTRACONTEXT_SERVER_NAME.to_string()]),
            )?;
            if let Some(failure) = result.failed.into_iter().next() {
                return Err(CoreError::msg(failure.message));
            }
        }
    }
    ensure_ultracontext_server(db, env)?;
    let servers = load_servers(db)?;
    if let Some(server) = servers
        .iter()
        .find(|server| server.name == ULTRACONTEXT_SERVER_NAME)
    {
        project_mcp_files(env, std::slice::from_ref(server))?;
    }
    Ok(())
}

fn build_mcp_catalog(db: &AppDatabase, env: &HostEnvironment) -> CoreResult<McpCatalogView> {
    let servers = load_servers(db)?;
    let installed = HarnessEnvironment::installed(env);
    let managed_names: BTreeSet<String> = servers.iter().map(|s| s.name.clone()).collect();

    let managed = servers
        .iter()
        .map(|record| {
            let preview = preview_for(
                &record.transport,
                record.command.as_deref(),
                record.url.as_deref(),
            );
            let variants = record
                .variants
                .iter()
                .map(|variant| McpVariantView {
                    harness: variant.harness,
                    scope: variant.scope.clone(),
                    project_path: variant.project_path.clone(),
                    masked_config: mask_json(&variant.config_json),
                })
                .collect();
            McpServerView {
                id: record.id.clone(),
                name: record.name.clone(),
                transport: record.transport.clone(),
                command: record.command.clone(),
                url: record.url.clone(),
                preview,
                enabled: record.enabled.clone(),
                masked_config: mask_json(&record.config_json),
                variants,
                required: record.name == ULTRACONTEXT_SERVER_NAME,
            }
        })
        .collect();

    let entries = discover_all(db, env)?;
    let groups = group_discovered(entries);
    let mut unmanaged = Vec::new();
    for (name, group) in groups {
        if managed_names.contains(&name) {
            continue;
        }
        if let Some(view) = unmanaged_view(&name, &group) {
            unmanaged.push(view);
        }
    }

    Ok(McpCatalogView {
        managed,
        unmanaged,
        installed_harnesses: installed,
    })
}

pub fn mcp_import(
    db: &AppDatabase,
    env: &HostEnvironment,
    names: Option<Vec<String>>,
) -> CoreResult<McpImportResult> {
    ensure_schema(db)?;
    let servers = load_servers(db)?;
    let managed_names: BTreeSet<String> = servers.iter().map(|s| s.name.clone()).collect();
    let entries = discover_all(db, env)?;
    let mut groups = group_discovered(entries);

    let mut result = McpImportResult::default();
    let mut selected: Vec<String> = Vec::new();
    let mut seen = HashSet::new();
    match names {
        None => {
            selected = groups
                .keys()
                .filter(|name| !managed_names.contains(*name))
                .cloned()
                .collect();
        }
        Some(requested) => {
            for name in requested {
                if !seen.insert(name.clone()) {
                    continue;
                }
                if managed_names.contains(&name) {
                    result.skipped.push(name);
                } else if groups.contains_key(&name) {
                    selected.push(name);
                } else {
                    result.failed.push(ImportFailure {
                        name,
                        message: "not found in any harness configuration".to_string(),
                    });
                }
            }
        }
    }

    let mut pending: Vec<(ManagedServer, Vec<VariantRow>)> = Vec::new();
    for name in selected {
        if managed_names.contains(&name) {
            result.skipped.push(name);
            continue;
        }
        let Some(group) = groups.remove(&name) else {
            result.failed.push(ImportFailure {
                name,
                message: "not found in any harness configuration".to_string(),
            });
            continue;
        };
        let Some(representative) = group.first() else {
            continue;
        };
        let mut normalized = normalized_for_entry(representative);
        for entry in &group {
            let extra = normalize_config(&entry.raw_config);
            if normalized.command.is_none() {
                normalized.command = extra.command;
            }
            if normalized.args.is_empty() {
                normalized.args = extra.args;
            }
            for (key, value) in extra.env {
                normalized.env.entry(key).or_insert(value);
            }
            if normalized.url.is_none() {
                normalized.url = extra.url;
            }
            for (key, value) in extra.headers {
                normalized.headers.entry(key).or_insert(value);
            }
            if normalized.timeout.is_none() {
                normalized.timeout = extra.timeout;
            }
        }
        if normalized.url.is_some() && normalized.transport == "stdio" {
            normalized.transport = "http".to_string();
        }
        let canonical = canonical_config(&normalized);
        let mut enabled = BTreeMap::new();
        let mut variants = Vec::new();
        for entry in &group {
            enabled.insert(entry.harness.raw().to_string(), true);
            let config_json = serde_json::to_string(&entry.raw_config)?;
            variants.push(VariantRow {
                harness: entry.harness,
                scope: entry.scope.clone(),
                project_path: entry.project_path.clone(),
                config_json,
            });
        }
        let record = ManagedServer {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.clone(),
            transport: normalized.transport.clone(),
            command: normalized.command.clone(),
            url: normalized.url.clone(),
            config_json: serde_json::to_string(&canonical)?,
            enabled,
            variants: Vec::new(),
        };
        pending.push((record, variants));
    }

    if !pending.is_empty() {
        let imported_names: Vec<String> = pending.iter().map(|(r, _)| r.name.clone()).collect();
        db.with_tx(|tx| {
            for (record, variants) in &pending {
                save_server_tx(tx, record)?;
                for variant in variants {
                    tx.execute(
                        "INSERT OR REPLACE INTO mcp_server_variant (server_id, harness, scope, project_path, config_json) VALUES (?1, ?2, ?3, ?4, ?5)",
                        rusqlite::params![
                            record.id,
                            variant.harness.raw(),
                            variant.scope,
                            variant.project_path.clone().unwrap_or_default(),
                            variant.config_json,
                        ],
                    )?;
                }
            }
            Ok(())
        })?;
        result.imported.extend(imported_names);
    }
    Ok(result)
}

pub fn mcp_set_enabled(
    db: &AppDatabase,
    env: &HostEnvironment,
    server_id: &str,
    harness: HarnessApp,
    enabled: bool,
) -> CoreResult<McpCatalogView> {
    ensure_schema(db)?;
    let mut servers = load_servers(db)?;
    let Some(index) = servers.iter().position(|s| s.id == server_id) else {
        return Err(CoreError::NotFound(format!("mcp server {server_id}")));
    };
    if servers[index].name == ULTRACONTEXT_SERVER_NAME {
        if !enabled {
            return Err(CoreError::msg(
                "UltraContext is required for Berth and cannot be disabled.",
            ));
        }
        return build_mcp_catalog(db, env);
    }
    let original_enabled = servers[index].enabled.clone();
    servers[index]
        .enabled
        .insert(harness.raw().to_string(), enabled);
    save_server(db, &servers[index])?;

    if let Err(error) = project_mcp_files(env, &servers) {
        // Keep the catalog in sync with the files when projection fails.
        if let Some(record) = servers.get_mut(index) {
            record.enabled = original_enabled;
            let _ = save_server(db, record);
        }
        return Err(error);
    }
    build_mcp_catalog(db, env)
}

fn load_servers(db: &AppDatabase) -> CoreResult<Vec<ManagedServer>> {
    db.with_conn(|conn| {
        let mut variants_by_server: HashMap<String, Vec<VariantRow>> = HashMap::new();
        {
            let mut stmt = conn.prepare(
                "SELECT server_id, harness, scope, project_path, config_json FROM mcp_server_variant ORDER BY harness, scope, project_path",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                ))
            })?;
            for row in rows {
                let (server_id, harness_raw, scope, project_path, config_json) = row?;
                let Some(harness) = HarnessApp::from_raw(&harness_raw) else {
                    continue;
                };
                variants_by_server
                    .entry(server_id)
                    .or_default()
                    .push(VariantRow {
                        harness,
                        scope,
                        project_path: if project_path.is_empty() {
                            None
                        } else {
                            Some(project_path)
                        },
                        config_json,
                    });
            }
        }

        let mut stmt = conn.prepare(
            "SELECT id, name, transport, command, url, configJSON, enabledJSON FROM mcp_server ORDER BY name",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, String>(6)?,
            ))
        })?;
        let mut servers = Vec::new();
        for row in rows {
            let (id, name, transport, command, url, config_json, enabled_json) = row?;
            let enabled: BTreeMap<String, bool> =
                serde_json::from_str(&enabled_json).unwrap_or_default();
            let mut variants = variants_by_server.remove(&id).unwrap_or_default();
            variants.sort_by_key(|v| {
                (
                    v.harness.order(),
                    if v.scope == "global" { 0 } else { 1 },
                    v.project_path.clone().unwrap_or_default(),
                )
            });
            servers.push(ManagedServer {
                id,
                name,
                transport,
                command,
                url,
                config_json,
                enabled,
                variants,
            });
        }
        Ok(servers)
    })
}

fn save_server(db: &AppDatabase, record: &ManagedServer) -> CoreResult<()> {
    db.with_tx(|tx| save_server_tx(tx, record))
}

fn save_server_tx(tx: &rusqlite::Transaction<'_>, record: &ManagedServer) -> CoreResult<()> {
    let enabled = serde_json::to_string(&record.enabled)?;
    tx.execute(
        "INSERT INTO mcp_server (id, name, transport, command, url, configJSON, enabledJSON) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) ON CONFLICT(id) DO UPDATE SET name = excluded.name, transport = excluded.transport, command = excluded.command, url = excluded.url, configJSON = excluded.configJSON, enabledJSON = excluded.enabledJSON",
        rusqlite::params![
            record.id,
            record.name,
            record.transport,
            record.command,
            record.url,
            record.config_json,
            enabled,
        ],
    )?;
    Ok(())
}

// MARK: - Discovery

fn discover_all(db: &AppDatabase, env: &HostEnvironment) -> CoreResult<Vec<DiscoveredEntry>> {
    let mut entries: Vec<DiscoveredEntry> = Vec::new();
    for app in HarnessApp::ALL {
        discover_global(app, env, &mut entries);
    }
    let projects = indexed_project_paths(db);
    for project in projects {
        discover_project(&project, env, &mut entries);
    }
    // Dedupe repeated entries for the same harness/scope/project (e.g. two
    // Antigravity config files with the same server).
    let mut seen = HashSet::new();
    let mut deduped = Vec::new();
    for entry in entries {
        let key = (
            entry.name.clone(),
            entry.harness,
            entry.scope.clone(),
            entry.project_path.clone().unwrap_or_default(),
        );
        if seen.insert(key) {
            deduped.push(entry);
        }
    }
    deduped.sort_by(|a, b| {
        a.name
            .cmp(&b.name)
            .then_with(|| a.harness.order().cmp(&b.harness.order()))
            .then_with(|| scope_order(&a.scope).cmp(&scope_order(&b.scope)))
            .then_with(|| a.project_path.cmp(&b.project_path))
    });
    Ok(deduped)
}

fn scope_order(scope: &str) -> usize {
    if scope == "global" { 0 } else { 1 }
}

fn indexed_project_paths(db: &AppDatabase) -> Vec<String> {
    let mut paths = BTreeSet::new();
    let _ = db.with_conn(|conn| {
        if let Ok(mut stmt) = conn.prepare("SELECT path FROM project") {
            if let Ok(rows) = stmt.query_map([], |row| row.get::<_, String>(0)) {
                for row in rows.flatten() {
                    let trimmed = row.trim();
                    if !trimmed.is_empty() {
                        paths.insert(trimmed.to_string());
                    }
                }
            }
        }
        if let Ok(mut stmt) = conn.prepare("SELECT DISTINCT projectPath FROM session") {
            if let Ok(rows) = stmt.query_map([], |row| row.get::<_, String>(0)) {
                for row in rows.flatten() {
                    let trimmed = row.trim();
                    if !trimmed.is_empty() {
                        paths.insert(trimmed.to_string());
                    }
                }
            }
        }
        Ok(())
    });
    paths.into_iter().collect()
}

fn discover_global(app: HarnessApp, env: &HostEnvironment, out: &mut Vec<DiscoveredEntry>) {
    match app {
        HarnessApp::ClaudeCode => {
            let path = env.home_path(".claude.json");
            read_mcp_servers_json(app, &path, "global", None, out);
        }
        HarnessApp::Codex => {
            let path = env.home_path(".codex/config.toml");
            read_codex_servers(&path, "global", None, out);
        }
        HarnessApp::OpenCode => {
            let dir = opencode_config_dir(env);
            if let Some(path) =
                first_existing_file(&[dir.join("opencode.json"), dir.join("opencode.jsonc")])
            {
                read_opencode_servers(app, &path, "global", None, out);
            }
        }
        HarnessApp::Zcode => {
            let cli = env.home_path(".zcode/cli/config.json");
            let legacy = env.home_path(".zcode/config.json");
            let path = if cli.exists() { cli } else { legacy };
            read_zcode_servers(&path, "global", None, out);
        }
        HarnessApp::Antigravity => {
            for path in antigravity_config_candidates(env) {
                if path.is_file() {
                    read_mcp_servers_json(app, &path, "global", None, out);
                }
            }
        }
        HarnessApp::Cursor => {
            let path = env.home_path(".cursor/mcp.json");
            read_mcp_servers_json(app, &path, "global", None, out);
        }
    }
}

fn discover_project(project: &str, env: &HostEnvironment, out: &mut Vec<DiscoveredEntry>) {
    let root = Path::new(project);
    if !root.is_dir() {
        return;
    }
    let project_path = Some(project.to_string());
    let claude = root.join(".mcp.json");
    if claude.is_file() {
        read_mcp_servers_json(
            HarnessApp::ClaudeCode,
            &claude,
            "project",
            project_path.clone(),
            out,
        );
    }
    let opencode = first_existing_file(&[
        root.join("opencode.json"),
        root.join("opencode.jsonc"),
        root.join(".opencode/opencode.json"),
        root.join(".opencode/opencode.jsonc"),
    ]);
    if let Some(path) = opencode {
        read_opencode_servers(
            HarnessApp::OpenCode,
            &path,
            "project",
            project_path.clone(),
            out,
        );
    }
    let cursor = root.join(".cursor/mcp.json");
    if cursor.is_file() {
        read_mcp_servers_json(
            HarnessApp::Cursor,
            &cursor,
            "project",
            project_path.clone(),
            out,
        );
    }
    let _ = env;
}

fn first_existing_file(candidates: &[PathBuf]) -> Option<PathBuf> {
    candidates.iter().find(|path| path.is_file()).cloned()
}

fn antigravity_config_candidates(env: &HostEnvironment) -> Vec<PathBuf> {
    vec![
        env.home_path(".gemini/antigravity/mcp_config.json"),
        env.home_path(".gemini/config/mcp_config.json"),
        env.home_path(".gemini/antigravity/mcp.json"),
        env.home_path(".gemini/config/mcp.json"),
    ]
}

fn read_mcp_servers_json(
    app: HarnessApp,
    path: &Path,
    scope: &str,
    project_path: Option<String>,
    out: &mut Vec<DiscoveredEntry>,
) {
    let Ok(text) = fs::read_to_string(path) else {
        return;
    };
    let Ok(value) = parse_jsonc_value(&text) else {
        return;
    };
    let Some(root) = value.as_object() else {
        return;
    };
    let Some(servers) = root.get("mcpServers").and_then(Value::as_object) else {
        return;
    };
    for (name, raw) in servers {
        if raw.is_object() {
            out.push(DiscoveredEntry {
                name: name.clone(),
                harness: app,
                scope: scope.to_string(),
                project_path: project_path.clone(),
                raw_config: raw.clone(),
            });
        }
    }
}

fn read_opencode_servers(
    app: HarnessApp,
    path: &Path,
    scope: &str,
    project_path: Option<String>,
    out: &mut Vec<DiscoveredEntry>,
) {
    let Ok(text) = fs::read_to_string(path) else {
        return;
    };
    let Ok(value) = parse_jsonc_value(&text) else {
        return;
    };
    let Some(root) = value.as_object() else {
        return;
    };
    let Some(mcp) = root.get("mcp").and_then(Value::as_object) else {
        return;
    };
    for (name, raw) in mcp {
        if raw.is_object() {
            out.push(DiscoveredEntry {
                name: name.clone(),
                harness: app,
                scope: scope.to_string(),
                project_path: project_path.clone(),
                raw_config: raw.clone(),
            });
        }
    }
}

fn read_zcode_servers(
    path: &Path,
    scope: &str,
    project_path: Option<String>,
    out: &mut Vec<DiscoveredEntry>,
) {
    let Ok(text) = fs::read_to_string(path) else {
        return;
    };
    let Ok(value) = parse_jsonc_value(&text) else {
        return;
    };
    let Some(root) = value.as_object() else {
        return;
    };
    let Some(mcp) = root.get("mcp").and_then(Value::as_object) else {
        return;
    };
    let servers = if let Some(servers) = mcp.get("servers").and_then(Value::as_object) {
        servers
    } else if !mcp.contains_key("servers") {
        mcp
    } else {
        return;
    };
    for (name, raw) in servers {
        if raw.is_object() {
            out.push(DiscoveredEntry {
                name: name.clone(),
                harness: HarnessApp::Zcode,
                scope: scope.to_string(),
                project_path: project_path.clone(),
                raw_config: raw.clone(),
            });
        }
    }
}

fn read_codex_servers(
    path: &Path,
    scope: &str,
    project_path: Option<String>,
    out: &mut Vec<DiscoveredEntry>,
) {
    let Ok(text) = fs::read_to_string(path) else {
        return;
    };
    let Ok(doc) = text.parse::<DocumentMut>() else {
        return;
    };
    let Some(item) = doc.get("mcp_servers") else {
        return;
    };
    let pairs: Vec<(String, Value)> = match item {
        Item::Table(table) => table
            .iter()
            .filter_map(|(key, item)| {
                let value = item_to_json(item)?;
                Some((key.to_string(), value))
            })
            .collect(),
        Item::Value(TomlValue::InlineTable(inline)) => inline
            .iter()
            .filter_map(|(key, value)| {
                let json = toml_value_to_json(value)?;
                Some((key.to_string(), json))
            })
            .collect(),
        _ => Vec::new(),
    };
    for (name, raw) in pairs {
        if raw.is_object() {
            out.push(DiscoveredEntry {
                name,
                harness: HarnessApp::Codex,
                scope: scope.to_string(),
                project_path: project_path.clone(),
                raw_config: raw,
            });
        }
    }
}

fn parse_jsonc_value(text: &str) -> Result<Value, String> {
    let options = jsonc_parser::ParseOptions {
        allow_comments: true,
        allow_loose_object_property_names: false,
        allow_trailing_commas: true,
    };
    match jsonc_parser::parse_to_serde_value(text, &options) {
        Ok(Some(value)) => Ok(value),
        Ok(None) => Err("empty JSON document".to_string()),
        Err(err) => Err(err.to_string()),
    }
}

fn group_discovered(entries: Vec<DiscoveredEntry>) -> BTreeMap<String, Vec<DiscoveredEntry>> {
    let mut groups: BTreeMap<String, Vec<DiscoveredEntry>> = BTreeMap::new();
    for entry in entries {
        groups.entry(entry.name.clone()).or_default().push(entry);
    }
    for group in groups.values_mut() {
        group.sort_by(|a, b| {
            a.harness
                .order()
                .cmp(&b.harness.order())
                .then_with(|| scope_order(&a.scope).cmp(&scope_order(&b.scope)))
                .then_with(|| a.project_path.cmp(&b.project_path))
        });
    }
    groups
}

fn unmanaged_view(name: &str, group: &[DiscoveredEntry]) -> Option<UnmanagedMcpView> {
    let representative = group.first()?;
    let normalized = normalized_for_entry(representative);
    let mut harnesses = Vec::new();
    let mut scopes = Vec::new();
    let mut seen_harnesses = HashSet::new();
    let mut seen_scopes = HashSet::new();
    for entry in group {
        if seen_harnesses.insert(entry.harness) {
            harnesses.push(entry.harness);
        }
        let key = (
            entry.harness,
            entry.scope.clone(),
            entry.project_path.clone().unwrap_or_default(),
        );
        if seen_scopes.insert(key) {
            scopes.push(McpScope {
                harness: entry.harness,
                scope: entry.scope.clone(),
                project_path: entry.project_path.clone(),
            });
        }
    }
    harnesses.sort_by_key(|h| h.order());
    scopes.sort_by(|a, b| {
        a.harness
            .order()
            .cmp(&b.harness.order())
            .then_with(|| scope_order(&a.scope).cmp(&scope_order(&b.scope)))
            .then_with(|| a.project_path.cmp(&b.project_path))
    });
    let preview = preview_for(
        &normalized.transport,
        normalized.command.as_deref(),
        normalized.url.as_deref(),
    );
    let masked_config = mask_json(
        &serde_json::to_string(&representative.raw_config).unwrap_or_else(|_| "{}".to_string()),
    );
    Some(UnmanagedMcpView {
        name: name.to_string(),
        transport: normalized.transport,
        preview,
        command: normalized.command.clone(),
        configured_command: normalized.command,
        url: normalized.url,
        harnesses,
        scopes,
        masked_config,
        has_variants: group.len() > 1,
    })
}

// MARK: - Normalization

fn normalized_for_entry(entry: &DiscoveredEntry) -> Normalized {
    normalize_config(&entry.raw_config)
}

fn normalize_config(raw: &Value) -> Normalized {
    let Some(object) = raw.as_object() else {
        return Normalized {
            transport: "stdio".to_string(),
            ..Default::default()
        };
    };
    let mut normalized = Normalized::default();

    let command_value = object.get("command");
    match command_value {
        Some(Value::String(command)) => normalized.command = Some(command.clone()),
        Some(Value::Array(items)) => {
            let mut strings = items.iter().filter_map(|v| v.as_str().map(str::to_string));
            normalized.command = strings.next();
            normalized.args.extend(strings);
        }
        _ => {}
    }
    if let Some(args) = object.get("args").and_then(Value::as_array) {
        for arg in args {
            if let Some(arg) = arg.as_str() {
                normalized.args.push(arg.to_string());
            } else if !arg.is_null() {
                normalized.args.push(arg.to_string());
            }
        }
    }
    if let Some(env) = object
        .get("env")
        .or_else(|| object.get("environment"))
        .and_then(Value::as_object)
    {
        normalized.env = env.clone();
    }
    normalized.url = object
        .get("url")
        .or_else(|| object.get("httpUrl"))
        .or_else(|| object.get("http_url"))
        .and_then(Value::as_str)
        .map(str::to_string);
    if let Some(headers) = object
        .get("headers")
        .or_else(|| object.get("http_headers"))
        .and_then(Value::as_object)
    {
        normalized.headers = headers.clone();
    }
    normalized.timeout = object
        .get("timeout")
        .or_else(|| object.get("timeoutMs"))
        .or_else(|| object.get("timeout_ms"))
        .cloned();

    let explicit_type = object
        .get("type")
        .and_then(Value::as_str)
        .map(|s| s.to_ascii_lowercase());
    let is_remote_type = matches!(
        explicit_type.as_deref(),
        Some("remote" | "http" | "sse" | "streamable-http" | "streamable_http" | "streamableHttp")
    );
    let is_stdio_type = matches!(explicit_type.as_deref(), Some("local" | "stdio"));
    normalized.transport = if normalized.url.is_some() || is_remote_type {
        if is_stdio_type && normalized.url.is_none() {
            "stdio".to_string()
        } else {
            "http".to_string()
        }
    } else {
        "stdio".to_string()
    };
    normalized
}

fn canonical_config(normalized: &Normalized) -> Value {
    let mut object = Map::new();
    object.insert(
        "type".to_string(),
        Value::String(normalized.transport.clone()),
    );
    if let Some(command) = &normalized.command {
        object.insert("command".to_string(), Value::String(command.clone()));
    }
    if !normalized.args.is_empty() {
        object.insert(
            "args".to_string(),
            Value::Array(
                normalized
                    .args
                    .iter()
                    .map(|arg| Value::String(arg.clone()))
                    .collect(),
            ),
        );
    }
    if !normalized.env.is_empty() {
        object.insert("env".to_string(), Value::Object(normalized.env.clone()));
    }
    if let Some(url) = &normalized.url {
        object.insert("url".to_string(), Value::String(url.clone()));
    }
    if !normalized.headers.is_empty() {
        object.insert(
            "headers".to_string(),
            Value::Object(normalized.headers.clone()),
        );
    }
    if let Some(timeout) = &normalized.timeout {
        object.insert("timeout".to_string(), timeout.clone());
    }
    Value::Object(object)
}

fn preview_for(transport: &str, command: Option<&str>, url: Option<&str>) -> String {
    if let Some(url) = url {
        if let Some(host) = host_from_url(url) {
            return host;
        }
    }
    if let Some(command) = command {
        if !command.is_empty() {
            return command.to_string();
        }
    }
    transport.to_string()
}

fn host_from_url(url: &str) -> Option<String> {
    let after = match url.find("://") {
        Some(index) => &url[index + 3..],
        None => url,
    };
    let authority = after.split(['/', '?', '#']).next()?;
    if authority.is_empty() {
        return None;
    }
    let host_port = authority.rsplit('@').next()?;
    if host_port.starts_with('[') {
        if let Some(end) = host_port.find(']') {
            return Some(host_port[..=end].to_string());
        }
    }
    let host = host_port.split(':').next()?;
    if host.is_empty() {
        None
    } else {
        Some(host.to_string())
    }
}

fn effective_normalized(server: &ManagedServer) -> Normalized {
    let parsed: Value = serde_json::from_str(&server.config_json).unwrap_or(Value::Null);
    let has_fields = parsed
        .as_object()
        .map(|obj| {
            obj.keys()
                .any(|k| matches!(k.as_str(), "command" | "url" | "httpUrl" | "type"))
        })
        .unwrap_or(false);
    let mut normalized = normalize_config(&parsed);
    if !has_fields {
        normalized.transport = if server.transport.is_empty() {
            "stdio".to_string()
        } else {
            server.transport.clone()
        };
    } else if server.transport == "http" && normalized.url.is_none() {
        normalized.transport = "stdio".to_string();
    } else if server.transport == "http"
        && normalized.transport == "stdio"
        && normalized.url.is_some()
    {
        normalized.transport = "http".to_string();
    }
    if normalized.command.is_none() {
        normalized.command = server.command.clone();
    }
    if normalized.url.is_none() {
        normalized.url = server.url.clone();
    }
    if normalized.url.is_some() && normalized.transport == "stdio" && server.transport == "http" {
        normalized.transport = "http".to_string();
    }
    normalized
}

fn canonical_to_harness_config(
    app: HarnessApp,
    server: &ManagedServer,
    normalized: &Normalized,
) -> Value {
    let mut object = Map::new();
    let http = normalized.transport == "http" || normalized.url.is_some();
    match app {
        HarnessApp::ClaudeCode => {
            object.insert(
                "type".to_string(),
                Value::String(if http { "http" } else { "stdio" }.to_string()),
            );
            if let Some(command) = &normalized.command {
                object.insert("command".to_string(), Value::String(command.clone()));
            }
            if !normalized.args.is_empty() {
                object.insert(
                    "args".to_string(),
                    Value::Array(normalized.args.iter().cloned().map(Value::String).collect()),
                );
            }
            if !normalized.env.is_empty() {
                object.insert("env".to_string(), Value::Object(normalized.env.clone()));
            }
            if let Some(url) = &normalized.url {
                object.insert("url".to_string(), Value::String(url.clone()));
            }
            if !normalized.headers.is_empty() {
                object.insert(
                    "headers".to_string(),
                    Value::Object(normalized.headers.clone()),
                );
            }
        }
        HarnessApp::Cursor => {
            if let Some(command) = &normalized.command {
                object.insert("command".to_string(), Value::String(command.clone()));
            }
            if !normalized.args.is_empty() {
                object.insert(
                    "args".to_string(),
                    Value::Array(normalized.args.iter().cloned().map(Value::String).collect()),
                );
            }
            if !normalized.env.is_empty() {
                object.insert("env".to_string(), Value::Object(normalized.env.clone()));
            }
            if let Some(url) = &normalized.url {
                object.insert("url".to_string(), Value::String(url.clone()));
            }
            if !normalized.headers.is_empty() {
                object.insert(
                    "headers".to_string(),
                    Value::Object(normalized.headers.clone()),
                );
            }
        }
        HarnessApp::OpenCode => {
            if http {
                object.insert("type".to_string(), Value::String("remote".to_string()));
                if let Some(url) = &normalized.url {
                    object.insert("url".to_string(), Value::String(url.clone()));
                }
                if !normalized.headers.is_empty() {
                    object.insert(
                        "headers".to_string(),
                        Value::Object(normalized.headers.clone()),
                    );
                }
            } else {
                object.insert("type".to_string(), Value::String("local".to_string()));
                if let Some(command) = &normalized.command {
                    let mut command_array = vec![Value::String(command.clone())];
                    command_array.extend(normalized.args.iter().cloned().map(Value::String));
                    object.insert("command".to_string(), Value::Array(command_array));
                }
                if !normalized.env.is_empty() {
                    object.insert(
                        "environment".to_string(),
                        Value::Object(normalized.env.clone()),
                    );
                }
            }
            object.insert("enabled".to_string(), Value::Bool(true));
        }
        HarnessApp::Zcode => {
            object.insert(
                "type".to_string(),
                Value::String(if http { "http" } else { "stdio" }.to_string()),
            );
            if let Some(command) = &normalized.command {
                object.insert("command".to_string(), Value::String(command.clone()));
            }
            if !normalized.args.is_empty() {
                object.insert(
                    "args".to_string(),
                    Value::Array(normalized.args.iter().cloned().map(Value::String).collect()),
                );
            }
            if !normalized.env.is_empty() {
                object.insert("env".to_string(), Value::Object(normalized.env.clone()));
            }
            if let Some(url) = &normalized.url {
                object.insert("url".to_string(), Value::String(url.clone()));
            }
            if !normalized.headers.is_empty() {
                object.insert(
                    "headers".to_string(),
                    Value::Object(normalized.headers.clone()),
                );
            }
            if let Some(timeout) = &normalized.timeout {
                object.insert("timeoutMs".to_string(), timeout.clone());
            }
        }
        HarnessApp::Antigravity => {
            if let Some(command) = &normalized.command {
                object.insert("command".to_string(), Value::String(command.clone()));
            }
            if !normalized.args.is_empty() {
                object.insert(
                    "args".to_string(),
                    Value::Array(normalized.args.iter().cloned().map(Value::String).collect()),
                );
            }
            if !normalized.env.is_empty() {
                object.insert("env".to_string(), Value::Object(normalized.env.clone()));
            }
            if let Some(url) = &normalized.url {
                object.insert("httpUrl".to_string(), Value::String(url.clone()));
            }
            if !normalized.headers.is_empty() {
                object.insert(
                    "headers".to_string(),
                    Value::Object(normalized.headers.clone()),
                );
            }
        }
        HarnessApp::Codex => {
            if let Some(command) = &normalized.command {
                object.insert("command".to_string(), Value::String(command.clone()));
            }
            if !normalized.args.is_empty() {
                object.insert(
                    "args".to_string(),
                    Value::Array(normalized.args.iter().cloned().map(Value::String).collect()),
                );
            }
            if !normalized.env.is_empty() {
                object.insert("env".to_string(), Value::Object(normalized.env.clone()));
            }
            if let Some(url) = &normalized.url {
                object.insert("url".to_string(), Value::String(url.clone()));
            }
            if !normalized.headers.is_empty() {
                object.insert(
                    "http_headers".to_string(),
                    Value::Object(normalized.headers.clone()),
                );
            }
        }
    }
    if object.is_empty() {
        // Never project an empty config. Fall back to the catalog row fields.
        if let Some(url) = &server.url {
            object.insert("url".to_string(), Value::String(url.clone()));
        }
        if let Some(command) = &server.command {
            object.insert("command".to_string(), Value::String(command.clone()));
        }
        if object.is_empty() {
            object.insert(
                "type".to_string(),
                Value::String(if http { "http" } else { "stdio" }.to_string()),
            );
        }
    }
    Value::Object(object)
}

fn desired_config_for(server: &ManagedServer, app: HarnessApp) -> Value {
    let preferred_variant = server
        .variants
        .iter()
        .find(|v| v.harness == app && v.scope == "global" && v.project_path.is_none())
        .or_else(|| server.variants.iter().find(|v| v.harness == app));
    if let Some(variant) = preferred_variant {
        if let Ok(value) = serde_json::from_str::<Value>(&variant.config_json) {
            if let Some(object) = value.as_object() {
                if !object.is_empty() {
                    let mut shaped = object.clone();
                    if app == HarnessApp::OpenCode {
                        let valid_remote = shaped.get("type").and_then(Value::as_str)
                            == Some("remote")
                            && shaped.get("url").and_then(Value::as_str).is_some();
                        let valid_local = shaped.get("type").and_then(Value::as_str)
                            == Some("local")
                            && shaped
                                .get("command")
                                .map(|v| v.is_string() || v.is_array())
                                .unwrap_or(false);
                        if valid_remote || valid_local {
                            shaped.insert("enabled".to_string(), Value::Bool(true));
                            return Value::Object(shaped);
                        }
                    } else {
                        return Value::Object(shaped);
                    }
                }
            }
        }
    }
    let normalized = effective_normalized(server);
    canonical_to_harness_config(app, server, &normalized)
}

// MARK: - Projection

struct AppliedFile {
    path: PathBuf,
    original: Option<Vec<u8>>,
}

fn project_mcp_files(env: &HostEnvironment, servers: &[ManagedServer]) -> CoreResult<()> {
    let installed = HarnessEnvironment::installed(env);
    let mut applied: Vec<AppliedFile> = Vec::new();
    let result = (|| -> CoreResult<()> {
        for app in HarnessApp::ALL {
            if !installed.contains(&app) {
                continue;
            }
            let targets = projected_files_for(app, env, servers)?;
            for target in targets {
                if !target.write_needed {
                    continue;
                }
                if target.original.is_some() {
                    let _ = HarnessBackup::backup(&target.path, false)?;
                } else if let Some(parent) = target.path.parent() {
                    fs::create_dir_all(parent)?;
                }
                atomic_write(&target.path, &target.desired)?;
                applied.push(AppliedFile {
                    path: target.path,
                    original: target.original,
                });
            }
        }
        Ok(())
    })();
    if let Err(error) = result {
        for entry in applied.into_iter().rev() {
            match entry.original {
                Some(bytes) => {
                    let _ = atomic_write(&entry.path, &bytes);
                }
                None => {
                    let _ = remove_path_if_exists(&entry.path);
                }
            }
        }
        return Err(error);
    }
    Ok(())
}

struct FileTarget {
    path: PathBuf,
    original: Option<Vec<u8>>,
    desired: Vec<u8>,
    write_needed: bool,
}

fn read_original(path: &Path) -> CoreResult<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.into()),
    }
}

fn json_semantically_equal(original: &[u8], desired: &[u8]) -> bool {
    let Ok(orig_text) = std::str::from_utf8(original) else {
        return false;
    };
    let Ok(desired_text) = std::str::from_utf8(desired) else {
        return false;
    };
    let (Ok(orig), Ok(new)) = (
        parse_jsonc_value(orig_text),
        parse_jsonc_value(desired_text),
    ) else {
        return false;
    };
    orig == new
}

fn json_target(
    app: HarnessApp,
    path: PathBuf,
    servers: &[ManagedServer],
) -> CoreResult<FileTarget> {
    let any_enabled = servers.iter().any(|s| enabled_for(s, app));
    let original = read_original(&path)?;
    if original.is_none() && !any_enabled {
        return Ok(FileTarget {
            path,
            original,
            desired: Vec::new(),
            write_needed: false,
        });
    }
    let desired_value = projected_json_root(app, original.as_deref(), servers)?;
    let desired = serde_json::to_string_pretty(&desired_value)?.into_bytes();
    let write_needed = match &original {
        Some(bytes) => bytes != &desired && !json_semantically_equal(bytes, &desired),
        None => true,
    };
    Ok(FileTarget {
        path,
        original,
        desired,
        write_needed,
    })
}

fn projected_json_root(
    app: HarnessApp,
    original: Option<&[u8]>,
    servers: &[ManagedServer],
) -> CoreResult<Value> {
    let mut root: Map<String, Value> = match original {
        None => Map::new(),
        Some(bytes) => {
            let text = std::str::from_utf8(bytes)
                .map_err(|_| CoreError::msg("configuration file is not valid UTF-8"))?;
            let value = parse_jsonc_value(text)
                .map_err(|err| CoreError::msg(format!("invalid JSON configuration: {err}")))?;
            match value {
                Value::Object(map) => map,
                _ => {
                    return Err(CoreError::msg(
                        "configuration file root is not a JSON object",
                    ));
                }
            }
        }
    };
    let managed_names: HashSet<&str> = servers.iter().map(|s| s.name.as_str()).collect();

    match app {
        HarnessApp::ClaudeCode | HarnessApp::Cursor | HarnessApp::Antigravity => {
            let had_key = root.contains_key("mcpServers");
            let mut current = match root.remove("mcpServers") {
                Some(Value::Object(map)) => map,
                Some(_) => return Err(CoreError::msg("mcpServers is not an object")),
                None => Map::new(),
            };
            current.retain(|name, _| !managed_names.contains(name.as_str()));
            for server in servers.iter().filter(|s| enabled_for(s, app)) {
                current.insert(server.name.clone(), desired_config_for(server, app));
            }
            if had_key || !current.is_empty() {
                root.insert("mcpServers".to_string(), Value::Object(current));
            }
        }
        HarnessApp::OpenCode => {
            let had_key = root.contains_key("mcp");
            let mut current = match root.remove("mcp") {
                Some(Value::Object(map)) => map,
                Some(_) => return Err(CoreError::msg("mcp is not an object")),
                None => Map::new(),
            };
            current.retain(|name, _| !managed_names.contains(name.as_str()));
            for server in servers.iter().filter(|s| enabled_for(s, app)) {
                current.insert(server.name.clone(), desired_config_for(server, app));
            }
            if had_key || !current.is_empty() {
                root.insert("mcp".to_string(), Value::Object(current));
            }
        }
        HarnessApp::Zcode => {
            let had_mcp = root.contains_key("mcp");
            let mut mcp = match root.remove("mcp") {
                Some(Value::Object(map)) => map,
                Some(_) => return Err(CoreError::msg("mcp is not an object")),
                None => Map::new(),
            };
            let mut current = match mcp.remove("servers") {
                Some(Value::Object(map)) => map,
                Some(_) => return Err(CoreError::msg("mcp.servers is not an object")),
                None => Map::new(),
            };
            current.retain(|name, _| !managed_names.contains(name.as_str()));
            for server in servers.iter().filter(|s| enabled_for(s, app)) {
                current.insert(server.name.clone(), desired_config_for(server, app));
            }
            if !current.is_empty() || mcp.contains_key("servers") || had_mcp {
                mcp.insert("servers".to_string(), Value::Object(current));
            }
            if had_mcp || !mcp.is_empty() {
                root.insert("mcp".to_string(), Value::Object(mcp));
            }
        }
        HarnessApp::Codex => unreachable!(),
    }
    Ok(Value::Object(root))
}

fn projected_files_for(
    app: HarnessApp,
    env: &HostEnvironment,
    servers: &[ManagedServer],
) -> CoreResult<Vec<FileTarget>> {
    match app {
        HarnessApp::ClaudeCode => Ok(vec![json_target(
            app,
            env.home_path(".claude.json"),
            servers,
        )?]),
        HarnessApp::Cursor => Ok(vec![json_target(
            app,
            env.home_path(".cursor/mcp.json"),
            servers,
        )?]),
        HarnessApp::OpenCode => {
            let dir = opencode_config_dir(env);
            let json_path = dir.join("opencode.json");
            let jsonc_path = dir.join("opencode.jsonc");
            let path = if json_path.exists() {
                json_path
            } else if jsonc_path.exists() {
                jsonc_path
            } else {
                json_path
            };
            Ok(vec![json_target(app, path, servers)?])
        }
        HarnessApp::Zcode => {
            let cli = env.home_path(".zcode/cli/config.json");
            let legacy = env.home_path(".zcode/config.json");
            let path = if cli.exists() {
                cli
            } else if legacy.exists() {
                legacy
            } else {
                cli
            };
            Ok(vec![json_target(app, path, servers)?])
        }
        HarnessApp::Antigravity => {
            let candidates = antigravity_config_candidates(env);
            let existing: Vec<PathBuf> =
                candidates.iter().filter(|p| p.exists()).cloned().collect();
            let paths = if existing.is_empty() {
                let any_enabled = servers.iter().any(|s| enabled_for(s, app));
                if !any_enabled {
                    return Ok(Vec::new());
                }
                let primary = if env.home_path(".gemini/antigravity").is_dir() {
                    env.home_path(".gemini/antigravity/mcp_config.json")
                } else if env.home_path(".gemini/config").is_dir() {
                    env.home_path(".gemini/config/mcp_config.json")
                } else {
                    env.home_path(".gemini/antigravity/mcp_config.json")
                };
                vec![primary]
            } else {
                existing
            };
            let mut targets = Vec::new();
            for path in paths {
                targets.push(json_target(app, path, servers)?);
            }
            Ok(targets)
        }
        HarnessApp::Codex => Ok(vec![codex_target(env, servers)?]),
    }
}

fn codex_target(env: &HostEnvironment, servers: &[ManagedServer]) -> CoreResult<FileTarget> {
    let path = env.home_path(".codex/config.toml");
    let any_enabled = servers.iter().any(|s| enabled_for(s, HarnessApp::Codex));
    let original = read_original(&path)?;
    if original.is_none() && !any_enabled {
        return Ok(FileTarget {
            path,
            original,
            desired: Vec::new(),
            write_needed: false,
        });
    }
    let existing_text = match &original {
        Some(bytes) => Some(
            std::str::from_utf8(bytes)
                .map_err(|_| CoreError::msg("Codex config is not valid UTF-8"))?
                .to_string(),
        ),
        None => None,
    };
    let desired_text = projected_codex_text(existing_text.as_deref(), servers)?;
    let desired = desired_text.into_bytes();
    let write_needed = match &original {
        Some(bytes) => bytes != &desired,
        None => true,
    };
    Ok(FileTarget {
        path,
        original,
        desired,
        write_needed,
    })
}

fn enabled_for(server: &ManagedServer, app: HarnessApp) -> bool {
    server.enabled.get(app.raw()).copied().unwrap_or(false)
}

fn projected_codex_text(existing: Option<&str>, servers: &[ManagedServer]) -> CoreResult<String> {
    let original = existing.unwrap_or("");
    let mut doc = if original.trim().is_empty() {
        DocumentMut::new()
    } else {
        original
            .parse::<DocumentMut>()
            .map_err(|err| CoreError::msg(format!("invalid Codex TOML configuration: {err}")))?
    };
    let original_item = doc.remove("mcp_servers");
    let mut changed = false;
    let mut table = match original_item.clone() {
        None => Table::new(),
        Some(Item::Table(table)) => table,
        Some(Item::Value(TomlValue::InlineTable(inline))) => inline_table_to_table(&inline),
        Some(_) => return Err(CoreError::msg("mcp_servers must be a table")),
    };

    let managed_names: HashSet<String> = servers.iter().map(|s| s.name.clone()).collect();
    let existing_keys: Vec<String> = table.iter().map(|(k, _)| k.to_string()).collect();
    for key in existing_keys {
        if !managed_names.contains(&key) {
            continue;
        }
        let Some(server) = servers.iter().find(|s| s.name == key) else {
            continue;
        };
        if enabled_for(server, HarnessApp::Codex) {
            let desired = desired_config_for(server, HarnessApp::Codex);
            let existing_json = table.get(&key).and_then(item_to_json);
            if existing_json.as_ref() == Some(&desired) {
                continue;
            }
        }
        table.remove(&key);
        changed = true;
    }

    for server in servers.iter().filter(|s| enabled_for(s, HarnessApp::Codex)) {
        if table.contains_key(&server.name) {
            continue;
        }
        let desired = desired_config_for(server, HarnessApp::Codex);
        if let Value::Object(map) = desired {
            let server_table = json_object_to_toml_table(&map);
            table.insert(&server.name, Item::Table(server_table));
            changed = true;
        }
    }

    if !changed {
        if let Some(item) = original_item {
            doc.insert("mcp_servers", item);
        }
        return Ok(original.to_string());
    }

    if !table.is_empty() {
        let all_tables = table.iter().all(|(_, item)| matches!(item, Item::Table(_)));
        if all_tables {
            table.set_implicit(true);
        }
        doc.insert("mcp_servers", Item::Table(table));
    }
    Ok(doc.to_string())
}

fn inline_table_to_table(inline: &InlineTable) -> Table {
    let mut table = Table::new();
    for (key, value) in inline.iter() {
        table.insert(key, Item::Value(value.clone()));
    }
    table
}

fn json_object_to_toml_table(map: &Map<String, Value>) -> Table {
    let mut table = Table::new();
    for (key, value) in map {
        if let Some(item) = json_to_toml_item(value) {
            table.insert(key, item);
        }
    }
    table
}

fn json_to_toml_item(value: &Value) -> Option<Item> {
    match value {
        Value::Object(map) => Some(Item::Table(json_object_to_toml_table(map))),
        Value::Array(items) => {
            let mut array = Array::new();
            for item in items {
                if let Some(value) = json_to_toml_value(item) {
                    array.push(value);
                }
            }
            Some(Item::Value(TomlValue::Array(array)))
        }
        Value::String(_) | Value::Number(_) | Value::Bool(_) => {
            json_to_toml_value(value).map(Item::Value)
        }
        Value::Null => None,
    }
}

fn json_to_toml_value(value: &Value) -> Option<TomlValue> {
    match value {
        Value::String(s) => Some(toml_string_value(s)),
        Value::Bool(b) => Some(TomlValue::from(*b)),
        Value::Number(number) => {
            if let Some(i) = number.as_i64() {
                Some(TomlValue::from(i))
            } else if let Some(u) = number.as_u64() {
                if u <= i64::MAX as u64 {
                    Some(TomlValue::from(u as i64))
                } else {
                    Some(TomlValue::from(u as f64))
                }
            } else {
                number.as_f64().map(TomlValue::from)
            }
        }
        Value::Array(items) => {
            let mut array = Array::new();
            for item in items {
                if let Some(value) = json_to_toml_value(item) {
                    array.push(value);
                }
            }
            Some(TomlValue::Array(array))
        }
        Value::Object(map) => {
            let mut inline = InlineTable::new();
            for (key, value) in map {
                if let Some(value) = json_to_toml_value(value) {
                    inline.insert(key, value);
                }
            }
            Some(TomlValue::InlineTable(inline))
        }
        Value::Null => None,
    }
}

fn toml_string_value(value: &str) -> TomlValue {
    let repr = toml_basic_string_repr(value);
    match TomlValue::from_str(&repr) {
        Ok(parsed) => parsed,
        Err(_) => TomlValue::from(value.to_string()),
    }
}

fn toml_basic_string_repr(value: &str) -> String {
    let mut result = String::with_capacity(value.len() + 2);
    result.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => result.push_str("\\\\"),
            '"' => result.push_str("\\\""),
            '\u{08}' => result.push_str("\\b"),
            '\t' => result.push_str("\\t"),
            '\n' => result.push_str("\\n"),
            '\u{0c}' => result.push_str("\\f"),
            '\r' => result.push_str("\\r"),
            c => {
                let code = c as u32;
                if code <= 0x1F || (0x7F..=0x9F).contains(&code) {
                    result.push_str(&format!("\\u{code:04X}"));
                } else {
                    result.push(c);
                }
            }
        }
    }
    result.push('"');
    result
}

fn item_to_json(item: &Item) -> Option<Value> {
    match item {
        Item::Value(value) => toml_value_to_json(value),
        Item::Table(table) => Some(table_to_json(table)),
        Item::ArrayOfTables(array) => {
            let mut values = Vec::new();
            for table in array.iter() {
                values.push(table_to_json(table));
            }
            Some(Value::Array(values))
        }
        Item::None => None,
    }
}

fn table_to_json(table: &Table) -> Value {
    let mut map = Map::new();
    for (key, item) in table.iter() {
        if let Some(value) = item_to_json(item) {
            map.insert(key.to_string(), value);
        }
    }
    Value::Object(map)
}

fn toml_value_to_json(value: &TomlValue) -> Option<Value> {
    match value {
        TomlValue::String(value) => Some(Value::String(value.value().clone())),
        TomlValue::Integer(value) => Some(Value::from(*value.value())),
        TomlValue::Float(value) => serde_json::Number::from_f64(*value.value()).map(Value::Number),
        TomlValue::Boolean(value) => Some(Value::Bool(*value.value())),
        TomlValue::Datetime(value) => Some(Value::String(value.value().to_string())),
        TomlValue::Array(array) => {
            let mut values = Vec::new();
            for item in array.iter() {
                if let Some(value) = toml_value_to_json(item) {
                    values.push(value);
                }
            }
            Some(Value::Array(values))
        }
        TomlValue::InlineTable(inline) => {
            let mut map = Map::new();
            for (key, value) in inline.iter() {
                if let Some(value) = toml_value_to_json(value) {
                    map.insert(key.to_string(), value);
                }
            }
            Some(Value::Object(map))
        }
    }
}

pub(crate) fn atomic_write(path: &Path, data: &[u8]) -> CoreResult<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("config");
    let temp_path = parent.join(format!(
        ".{file_name}.berth-tmp-{}",
        uuid::Uuid::new_v4()
    ));
    if let Err(error) = fs::write(&temp_path, data) {
        let _ = fs::remove_file(&temp_path);
        return Err(error.into());
    }
    if let Err(error) = fs::rename(&temp_path, path) {
        let _ = fs::remove_file(&temp_path);
        return Err(error.into());
    }
    Ok(())
}
