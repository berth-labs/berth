use super::backup::{HarnessBackup, copy_item, remove_path, remove_path_if_exists};
use super::mcp::atomic_write;
use super::{
    HarnessApp, HarnessEnvironment, ImportFailure, ensure_schema, opencode_config_dir, path_string,
};
use crate::agents::{CoreError, CoreResult};
use crate::db::AppDatabase;
use crate::environment::HostEnvironment;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

const SIDECAR_NAME: &str = ".berth-version";
const BUILTIN_VERSION: &str = "1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillSourceView {
    pub harness: HarnessApp,
    pub path: String,
    pub resolved_path: Option<String>,
    pub is_symlink: bool,
    pub valid: bool,
    pub content_hash: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnmanagedSkillView {
    pub name: String,
    pub description: Option<String>,
    pub version: Option<String>,
    pub harnesses: Vec<HarnessApp>,
    pub sources: Vec<SkillSourceView>,
    pub has_conflict: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrokenSkillLinkView {
    pub harness: HarnessApp,
    pub name: String,
    pub link_path: String,
    pub target: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagedSkillView {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: Option<String>,
    pub enabled: BTreeMap<String, bool>,
    pub source_harnesses: Vec<HarnessApp>,
    pub managed_path: String,
    #[serde(default)]
    pub required: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillCatalogView {
    pub managed: Vec<ManagedSkillView>,
    pub unmanaged: Vec<UnmanagedSkillView>,
    pub broken_links: Vec<BrokenSkillLinkView>,
    pub installed_harnesses: Vec<HarnessApp>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillMigrationPreviewItem {
    pub name: String,
    pub sources: Vec<SkillSourceView>,
    pub harnesses: Vec<HarnessApp>,
    pub has_conflict: bool,
    pub action: String,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillMigrationPreview {
    pub items: Vec<SkillMigrationPreviewItem>,
    pub conflicts: Vec<String>,
    pub broken_count: usize,
    pub total_valid: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SkillMigrationResult {
    pub migrated: Vec<String>,
    pub adopted_harnesses: BTreeMap<String, Vec<String>>,
    pub skipped_conflicts: Vec<String>,
    pub skipped_broken: usize,
    pub failed: Vec<ImportFailure>,
}

#[derive(Debug, Clone, Default)]
struct SkillRecord {
    id: String,
    name: String,
    version: String,
    enabled: BTreeMap<String, bool>,
}

#[derive(Debug, Clone, Default)]
struct Frontmatter {
    #[allow(dead_code)]
    name: Option<String>,
    description: Option<String>,
    version: Option<String>,
}

#[derive(Debug, Clone)]
struct SkillSource {
    view: SkillSourceView,
    canonical_dir: PathBuf,
    frontmatter: Frontmatter,
}

struct SkillDiscovery {
    groups: BTreeMap<String, Vec<SkillSource>>,
    broken: Vec<BrokenSkillLinkView>,
}

pub fn skills_root(env: &HostEnvironment) -> PathBuf {
    env.home_directory.join(".berth/skills")
}

const BUILTIN_SKILLS: [(&str, &str); 2] = [
    (
        "switch",
        "# switch\nUse Berth as the harness manager for MCP servers and skills.",
    ),
    (
        "ultracontext",
        "# ultracontext\nUse the UltraContext MCP tools `list_contexts`, `get_context_messages`, and `get_recent_activity` to share context across harnesses.\nDo not embed API keys in prompts or files.",
    ),
];

pub fn register_builtins(db: &AppDatabase, env: &HostEnvironment) -> CoreResult<()> {
    ensure_schema(db)?;
    migrate_builtin_names(db)?;
    let root = skills_root(env);
    fs::create_dir_all(&root)?;
    for (name, body) in BUILTIN_SKILLS {
        write_builtin_skill(&root, name, body)?;
    }
    let existing = load_skill_records(db)?;
    let existing_names: HashSet<String> = existing.into_iter().map(|s| s.name).collect();
    for (name, _) in BUILTIN_SKILLS {
        if existing_names.contains(name) {
            continue;
        }
        let mut enabled = BTreeMap::new();
        for app in HarnessApp::ALL {
            enabled.insert(app.raw().to_string(), true);
        }
        let record = SkillRecord {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.to_string(),
            version: BUILTIN_VERSION.to_string(),
            enabled,
        };
        save_skill(db, &record)?;
    }
    Ok(())
}

/// Registers builtin files/DB rows that are missing without touching existing
/// (possibly user-edited) managed sources. `register_builtins` remains the
/// explicit repair/stamp operation.
fn ensure_builtins_present(db: &AppDatabase, env: &HostEnvironment) -> CoreResult<()> {
    ensure_schema(db)?;
    migrate_builtin_names(db)?;
    let root = skills_root(env);
    fs::create_dir_all(&root)?;
    let legacy_dir = root.join("context-index");
    if legacy_dir.join(SIDECAR_NAME).is_file() {
        let _ = remove_path_if_exists(&legacy_dir);
    }
    for (name, body) in BUILTIN_SKILLS {
        let dir = root.join(name);
        fs::create_dir_all(&dir)?;
        let skill_path = dir.join("SKILL.md");
        if !skill_path.exists() {
            atomic_write(&skill_path, body.as_bytes())?;
        }
        let sidecar_path = dir.join(SIDECAR_NAME);
        if !sidecar_path.exists() {
            atomic_write(&sidecar_path, BUILTIN_VERSION.as_bytes())?;
        }
    }
    let existing = load_skill_records(db)?;
    let existing_names: HashSet<String> = existing.into_iter().map(|s| s.name).collect();
    for (name, _) in BUILTIN_SKILLS {
        if existing_names.contains(name) {
            continue;
        }
        let mut enabled = BTreeMap::new();
        for app in HarnessApp::ALL {
            enabled.insert(app.raw().to_string(), true);
        }
        let record = SkillRecord {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.to_string(),
            version: BUILTIN_VERSION.to_string(),
            enabled,
        };
        save_skill(db, &record)?;
    }
    Ok(())
}

fn migrate_builtin_names(db: &AppDatabase) -> CoreResult<()> {
    db.with_conn(|conn| {
        conn.execute(
            "DELETE FROM skill WHERE name = 'context-index' AND EXISTS (SELECT 1 FROM skill WHERE name = 'ultracontext')",
            [],
        )?;
        conn.execute(
            "UPDATE skill SET name = 'ultracontext' WHERE name = 'context-index'",
            [],
        )?;
        Ok(())
    })
}

/// Applies the required built-in skills to installed harnesses without touching user-managed
/// skills or overwriting sidecar-less edits.
pub fn apply_required_skill_defaults(
    db: &AppDatabase,
    env: &HostEnvironment,
) -> CoreResult<()> {
    ensure_builtins_present(db, env)?;
    let records = load_skill_records(db)?;
    let required: Vec<SkillRecord> = records
        .into_iter()
        .filter(|record| is_builtin_name(&record.name))
        .collect();
    apply_skill_records(db, env, &required, false)
}

pub fn skills_catalog(db: &AppDatabase, env: &HostEnvironment) -> CoreResult<SkillCatalogView> {
    ensure_schema(db)?;
    ensure_builtins_present(db, env)?;
    let root = skills_root(env);
    let records = load_skill_records(db)?;
    let managed_names: BTreeSet<String> = records.iter().map(|r| r.name.clone()).collect();

    let managed = records
        .iter()
        .map(|record| {
            let skill_dir = root.join(&record.name);
            let description = find_skill_md(&skill_dir)
                .and_then(|path| fs::read_to_string(path).ok())
                .and_then(|text| parse_frontmatter(&text).description);
            let source_harnesses = if is_builtin_name(&record.name) {
                Vec::new()
            } else {
                HarnessApp::ALL
                    .into_iter()
                    .filter(|app| record.enabled.get(app.raw()).copied().unwrap_or(false))
                    .collect()
            };
            ManagedSkillView {
                id: record.id.clone(),
                name: record.name.clone(),
                version: record.version.clone(),
                description,
                enabled: record.enabled.clone(),
                source_harnesses,
                managed_path: path_string(&skill_dir),
                required: is_builtin_name(&record.name),
            }
        })
        .collect();

    let discovery = scan_skills(env);
    let mut unmanaged = Vec::new();
    for (name, sources) in &discovery.groups {
        if managed_names.contains(name) {
            continue;
        }
        unmanaged.push(unmanaged_view(name, sources));
    }
    let installed = HarnessEnvironment::installed(env);
    Ok(SkillCatalogView {
        managed,
        unmanaged,
        broken_links: discovery.broken,
        installed_harnesses: installed,
    })
}

pub fn skill_set_enabled(
    db: &AppDatabase,
    env: &HostEnvironment,
    skill_id: &str,
    harness: HarnessApp,
    enabled: bool,
) -> CoreResult<SkillCatalogView> {
    ensure_schema(db)?;
    let records = load_skill_records(db)?;
    let Some(record) = records.into_iter().find(|s| s.id == skill_id) else {
        return Err(CoreError::NotFound(format!("skill {skill_id}")));
    };
    if is_builtin_name(&record.name) {
        if !enabled {
            return Err(CoreError::msg(
                "Built-in UltraContext skills are required for Berth and cannot be disabled.",
            ));
        }
        return skills_catalog(db, env);
    }
    let original_enabled = record.enabled.clone();
    let mut updated = record;
    updated.enabled.insert(harness.raw().to_string(), enabled);
    save_skill(db, &updated)?;
    if let Err(error) = apply_skills(db, env) {
        updated.enabled = original_enabled;
        let _ = save_skill(db, &updated);
        return Err(error);
    }
    skills_catalog(db, env)
}

pub fn skills_migrate_preview(
    db: &AppDatabase,
    env: &HostEnvironment,
    names: Option<Vec<String>>,
) -> CoreResult<SkillMigrationPreview> {
    ensure_schema(db)?;
    ensure_builtins_present(db, env)?;
    let discovery = scan_skills(env);
    let records = load_skill_records(db)?;
    let managed_names: BTreeSet<String> = records.iter().map(|r| r.name.clone()).collect();
    let root = skills_root(env);

    let groups: BTreeMap<String, &Vec<SkillSource>> = discovery
        .groups
        .iter()
        .filter(|(name, _)| !managed_names.contains(*name))
        .map(|(name, sources)| (name.clone(), sources))
        .collect();

    let requested: Vec<String> = match names {
        None => groups.keys().cloned().collect(),
        Some(list) => dedupe_preserve_order(list),
    };

    let mut items = Vec::new();
    for name in requested {
        if let Some(sources) = groups.get(&name) {
            items.push(preview_item(&name, sources, &root));
        } else {
            let detail = if managed_names.contains(&name) {
                "Already managed by Berth."
            } else if discovery.broken.iter().any(|b| b.name == name) {
                "Only broken links were found for this skill."
            } else {
                "No valid skill directory was found."
            };
            items.push(SkillMigrationPreviewItem {
                name,
                sources: Vec::new(),
                harnesses: Vec::new(),
                has_conflict: false,
                action: "skip".to_string(),
                detail: Some(detail.to_string()),
            });
        }
    }
    let conflicts: Vec<String> = items
        .iter()
        .filter(|item| item.action == "conflict")
        .map(|item| item.name.clone())
        .collect();
    let total_valid = items
        .iter()
        .filter(|item| item.action == "create" || item.action == "adopt")
        .count();
    Ok(SkillMigrationPreview {
        items,
        conflicts,
        broken_count: discovery.broken.len(),
        total_valid,
    })
}

pub fn skills_migrate(
    db: &AppDatabase,
    env: &HostEnvironment,
    names: Option<Vec<String>>,
) -> CoreResult<SkillMigrationResult> {
    ensure_schema(db)?;
    ensure_builtins_present(db, env)?;
    let discovery = scan_skills(env);
    let records = load_skill_records(db)?;
    let managed_names: BTreeSet<String> = records.iter().map(|r| r.name.clone()).collect();
    let root = skills_root(env);

    let groups: BTreeMap<String, &Vec<SkillSource>> = discovery
        .groups
        .iter()
        .filter(|(name, _)| !managed_names.contains(*name))
        .map(|(name, sources)| (name.clone(), sources))
        .collect();

    let requested: Vec<String> = match &names {
        None => groups.keys().cloned().collect(),
        Some(list) => dedupe_preserve_order(list.clone()),
    };
    let mut result = SkillMigrationResult::default();

    for name in requested {
        if managed_names.contains(&name) {
            continue;
        }
        let Some(sources) = groups.get(&name) else {
            if names.is_some() && !discovery.broken.iter().any(|b| b.name == name) {
                result.failed.push(ImportFailure {
                    name,
                    message: "no valid skill directory was found".to_string(),
                });
            }
            continue;
        };
        if has_source_conflict(sources) {
            result.skipped_conflicts.push(name);
            continue;
        }
        let managed_dir = root.join(&name);
        if fs::symlink_metadata(&managed_dir).is_ok() {
            let canonical = &sources[0].canonical_dir;
            let matches = match (snapshot_dir(canonical), snapshot_dir(&managed_dir)) {
                (Ok(a), Ok(b)) => a == b,
                _ => false,
            };
            if !matches {
                result.skipped_conflicts.push(name);
                continue;
            }
        }
        match migrate_single_skill(db, env, &name, sources) {
            Ok(adopted) => {
                result.migrated.push(name.clone());
                result.adopted_harnesses.insert(name, adopted);
            }
            Err(error) => {
                result.failed.push(ImportFailure {
                    name,
                    message: error.to_string(),
                });
            }
        }
    }

    result.skipped_broken = discovery.broken.len();
    Ok(result)
}

// MARK: - DB

fn load_skill_records(db: &AppDatabase) -> CoreResult<Vec<SkillRecord>> {
    db.with_conn(|conn| {
        let mut stmt =
            conn.prepare("SELECT id, name, version, enabledJSON FROM skill ORDER BY name")?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })?;
        let mut records = Vec::new();
        for row in rows {
            let (id, name, version, enabled_json) = row?;
            let enabled: BTreeMap<String, bool> =
                serde_json::from_str(&enabled_json).unwrap_or_default();
            records.push(SkillRecord {
                id,
                name,
                version,
                enabled,
            });
        }
        Ok(records)
    })
}

fn save_skill(db: &AppDatabase, record: &SkillRecord) -> CoreResult<()> {
    let enabled = serde_json::to_string(&record.enabled)?;
    db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO skill (id, name, version, enabledJSON) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(id) DO UPDATE SET name = excluded.name, version = excluded.version, enabledJSON = excluded.enabledJSON",
            rusqlite::params![record.id, record.name, record.version, enabled],
        )?;
        Ok(())
    })
}

// MARK: - Builtins and apply

fn is_builtin_name(name: &str) -> bool {
    name == "switch" || name == "ultracontext"
}

fn write_builtin_skill(root: &Path, name: &str, body: &str) -> CoreResult<()> {
    let dir = root.join(name);
    fs::create_dir_all(&dir)?;
    let skill_path = dir.join("SKILL.md");
    let sidecar_path = dir.join(SIDECAR_NAME);
    let existing_body = fs::read_to_string(&skill_path).ok();
    let existing_version = fs::read_to_string(&sidecar_path).ok();
    if existing_body.as_deref() == Some(body)
        && existing_version.as_deref() == Some(BUILTIN_VERSION)
    {
        return Ok(());
    }
    atomic_write(&skill_path, body.as_bytes())?;
    atomic_write(&sidecar_path, BUILTIN_VERSION.as_bytes())?;
    Ok(())
}

struct SkillChange {
    destination: PathBuf,
    backup_url: Option<PathBuf>,
    existed_before: bool,
}

fn apply_skills(db: &AppDatabase, env: &HostEnvironment) -> CoreResult<()> {
    let records = load_skill_records(db)?;
    apply_skill_records(db, env, &records, true)
}

fn apply_skill_records(
    _db: &AppDatabase,
    env: &HostEnvironment,
    records: &[SkillRecord],
    remove_disabled: bool,
) -> CoreResult<()> {
    let installed = HarnessEnvironment::installed(env);
    let root = skills_root(env);
    let mut changes: Vec<SkillChange> = Vec::new();
    let result = (|| -> CoreResult<()> {
        for skill in records {
            let source = root.join(&skill.name);
            for app in &installed {
                let destination = apply_skill_dir(*app, env).join(&skill.name);
                if skill.enabled.get(app.raw()).copied().unwrap_or(false) {
                    if let Some(change) = install_skill(&source, &destination, &skill.version)? {
                        changes.push(change);
                    }
                } else if remove_disabled {
                    if let Some(change) = remove_disabled_managed(&destination)? {
                        changes.push(change);
                    }
                }
            }
        }
        Ok(())
    })();
    if let Err(error) = result {
        rollback_changes(&changes);
        return Err(error);
    }
    Ok(())
}

fn install_skill(
    source: &Path,
    destination: &Path,
    version: &str,
) -> CoreResult<Option<SkillChange>> {
    let destination_exists = fs::symlink_metadata(destination).is_ok();
    if destination_exists {
        let sidecar = destination.join(SIDECAR_NAME);
        if !sidecar.is_file() {
            // Never clobber a sidecar-less user skill.
            return Ok(None);
        }
        let current = fs::read_to_string(&sidecar).unwrap_or_default();
        if current.trim() == version && directories_equal(source, destination) {
            return Ok(None);
        }
    }
    let Some(parent) = destination.parent() else {
        return Err(CoreError::msg("skill destination has no parent"));
    };
    fs::create_dir_all(parent)?;
    let Some(name) = destination.file_name().and_then(|n| n.to_str()) else {
        return Err(CoreError::msg("skill destination has no name"));
    };
    let staging = parent.join(format!(
        ".{name}.berth-staging-{}",
        uuid::Uuid::new_v4()
    ));
    let staging_result = (|| -> CoreResult<()> {
        copy_skill_contents(source, &staging)?;
        fs::write(staging.join(SIDECAR_NAME), version.as_bytes())?;
        Ok(())
    })();
    if let Err(error) = staging_result {
        let _ = remove_path_if_exists(&staging);
        return Err(error);
    }

    let mut backup_url = None;
    let mut did_remove_original = false;
    if destination_exists {
        backup_url = HarnessBackup::backup_dir(destination)?;
        if let Err(error) = remove_path(destination) {
            let _ = remove_path_if_exists(&staging);
            if let Some(backup) = &backup_url {
                if !destination.exists() {
                    let _ = copy_item(backup, destination);
                }
            }
            return Err(error.into());
        }
        did_remove_original = true;
    }
    match fs::rename(&staging, destination) {
        Ok(()) => Ok(Some(SkillChange {
            destination: destination.to_path_buf(),
            backup_url,
            existed_before: destination_exists,
        })),
        Err(error) => {
            let _ = remove_path_if_exists(&staging);
            if did_remove_original {
                if let Some(backup) = &backup_url {
                    let _ = remove_path_if_exists(destination);
                    let _ = copy_item(backup, destination);
                }
            } else if fs::symlink_metadata(destination).is_ok() {
                let _ = remove_path_if_exists(destination);
            }
            Err(error.into())
        }
    }
}

fn remove_disabled_managed(destination: &Path) -> CoreResult<Option<SkillChange>> {
    if fs::symlink_metadata(destination).is_err() {
        return Ok(None);
    }
    let sidecar = destination.join(SIDECAR_NAME);
    if !sidecar.is_file() {
        return Ok(None);
    }
    let backup_url = HarnessBackup::backup_dir(destination)?;
    remove_path(destination)?;
    Ok(Some(SkillChange {
        destination: destination.to_path_buf(),
        backup_url,
        existed_before: true,
    }))
}

fn rollback_changes(changes: &[SkillChange]) {
    for change in changes.iter().rev() {
        if change.existed_before {
            if let Some(backup_url) = &change.backup_url {
                let _ = remove_path_if_exists(&change.destination);
                let _ = copy_item(backup_url, &change.destination);
            }
        } else {
            let _ = remove_path_if_exists(&change.destination);
        }
    }
}

// MARK: - Discovery

fn skill_dirs_for_discovery(app: HarnessApp, env: &HostEnvironment) -> Vec<PathBuf> {
    let home = &env.home_directory;
    match app {
        HarnessApp::ClaudeCode => vec![home.join(".claude/skills")],
        HarnessApp::Codex => vec![home.join(".codex/skills")],
        HarnessApp::OpenCode => vec![opencode_config_dir(env).join("skills")],
        HarnessApp::Zcode => vec![home.join(".zcode/skills")],
        HarnessApp::Antigravity => vec![
            home.join(".gemini/config/skills"),
            home.join(".gemini/antigravity/skills"),
        ],
        HarnessApp::Cursor => vec![
            home.join(".cursor/skills"),
            home.join(".cursor/skills-cursor"),
        ],
    }
}

fn apply_skill_dir(app: HarnessApp, env: &HostEnvironment) -> PathBuf {
    let home = &env.home_directory;
    match app {
        HarnessApp::ClaudeCode => home.join(".claude/skills"),
        HarnessApp::Codex => home.join(".codex/skills"),
        HarnessApp::OpenCode => opencode_config_dir(env).join("skills"),
        HarnessApp::Zcode => home.join(".zcode/skills"),
        HarnessApp::Antigravity => {
            let primary = home.join(".gemini/config/skills");
            let legacy = home.join(".gemini/antigravity/skills");
            if primary.exists() || !legacy.exists() {
                primary
            } else {
                legacy
            }
        }
        HarnessApp::Cursor => home.join(".cursor/skills"),
    }
}

fn scan_skills(env: &HostEnvironment) -> SkillDiscovery {
    let mut groups: BTreeMap<String, Vec<SkillSource>> = BTreeMap::new();
    let mut broken = Vec::new();
    let mut hash_cache: HashMap<PathBuf, Option<String>> = HashMap::new();

    for app in HarnessApp::ALL {
        for root in skill_dirs_for_discovery(app, env) {
            let Ok(entries) = fs::read_dir(&root) else {
                continue;
            };
            let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
            paths.sort();
            for path in paths {
                let Some(name) = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(str::to_string)
                else {
                    continue;
                };
                if name.starts_with('.') {
                    continue;
                }
                let Ok(meta) = fs::symlink_metadata(&path) else {
                    continue;
                };
                if meta.file_type().is_symlink() {
                    match fs::canonicalize(&path) {
                        Ok(resolved) => {
                            if !resolved.is_dir() {
                                continue;
                            }
                            let Some(skill_md) = find_skill_md(&resolved) else {
                                continue;
                            };
                            let Ok(text) = fs::read_to_string(skill_md) else {
                                continue;
                            };
                            let frontmatter = parse_frontmatter(&text);
                            let content_hash = cached_hash(&resolved, &mut hash_cache);
                            let source = SkillSource {
                                view: SkillSourceView {
                                    harness: app,
                                    path: path_string(&path),
                                    resolved_path: Some(path_string(&resolved)),
                                    is_symlink: true,
                                    valid: true,
                                    content_hash,
                                },
                                canonical_dir: resolved,
                                frontmatter,
                            };
                            groups.entry(name).or_default().push(source);
                        }
                        Err(_) => {
                            let target = fs::read_link(&path).ok().map(|p| path_string(&p));
                            broken.push(BrokenSkillLinkView {
                                harness: app,
                                name,
                                link_path: path_string(&path),
                                target,
                            });
                        }
                    }
                } else if meta.is_dir() {
                    let Some(skill_md) = find_skill_md(&path) else {
                        continue;
                    };
                    let Ok(text) = fs::read_to_string(skill_md) else {
                        continue;
                    };
                    let frontmatter = parse_frontmatter(&text);
                    let content_hash = cached_hash(&path, &mut hash_cache);
                    let source = SkillSource {
                        view: SkillSourceView {
                            harness: app,
                            path: path_string(&path),
                            resolved_path: Some(path_string(&path)),
                            is_symlink: false,
                            valid: true,
                            content_hash,
                        },
                        canonical_dir: path,
                        frontmatter,
                    };
                    groups.entry(name).or_default().push(source);
                }
            }
        }
    }

    for sources in groups.values_mut() {
        sources.sort_by(|a, b| {
            a.view
                .harness
                .order()
                .cmp(&b.view.harness.order())
                .then_with(|| a.view.path.cmp(&b.view.path))
        });
    }
    broken.sort_by(|a, b| {
        a.harness
            .order()
            .cmp(&b.harness.order())
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.link_path.cmp(&b.link_path))
    });
    SkillDiscovery { groups, broken }
}

fn find_skill_md(dir: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    let mut fallback = None;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if name == "SKILL.md" && entry.path().is_file() {
            return Some(entry.path());
        }
        if name.eq_ignore_ascii_case("skill.md") && entry.path().is_file() {
            fallback = Some(entry.path());
        }
    }
    fallback
}

fn cached_hash(path: &Path, cache: &mut HashMap<PathBuf, Option<String>>) -> Option<String> {
    let key = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if let Some(value) = cache.get(&key) {
        return value.clone();
    }
    let value = snapshot_dir(&key)
        .ok()
        .map(|snapshot| hash_snapshot(&snapshot));
    cache.insert(key, value.clone());
    value
}

fn unmanaged_view(name: &str, sources: &[SkillSource]) -> UnmanagedSkillView {
    let first = sources.first();
    let description = first.and_then(|s| s.frontmatter.description.clone());
    let version = first.and_then(|s| s.frontmatter.version.clone());
    let mut harnesses = Vec::new();
    let mut seen = HashSet::new();
    for source in sources {
        if seen.insert(source.view.harness) {
            harnesses.push(source.view.harness);
        }
    }
    harnesses.sort_by_key(|h| h.order());
    UnmanagedSkillView {
        name: name.to_string(),
        description,
        version,
        harnesses,
        sources: sources.iter().map(|s| s.view.clone()).collect(),
        has_conflict: has_source_conflict(sources),
    }
}

fn has_source_conflict(sources: &[SkillSource]) -> bool {
    let mut hashes = HashSet::new();
    for source in sources {
        if let Some(hash) = &source.view.content_hash {
            hashes.insert(hash.clone());
        }
    }
    hashes.len() > 1
}

fn preview_item(name: &str, sources: &[SkillSource], root: &Path) -> SkillMigrationPreviewItem {
    let mut harnesses = Vec::new();
    let mut seen = HashSet::new();
    for source in sources {
        if seen.insert(source.view.harness) {
            harnesses.push(source.view.harness);
        }
    }
    harnesses.sort_by_key(|h| h.order());
    let source_conflict = has_source_conflict(sources);
    let managed_dir = root.join(name);
    let mut action = "create";
    let mut has_conflict = false;
    let mut detail = Some(format!("Will copy from {} location(s).", sources.len()));
    if source_conflict {
        action = "conflict";
        has_conflict = true;
        detail = Some("Different copies exist across harnesses.".to_string());
    } else if fs::symlink_metadata(&managed_dir).is_ok() {
        let canonical = &sources[0].canonical_dir;
        let matches = match (snapshot_dir(canonical), snapshot_dir(&managed_dir)) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        };
        if matches {
            action = "adopt";
            detail = Some("Managed copy already exists with matching content.".to_string());
        } else {
            action = "conflict";
            has_conflict = true;
            detail = Some("Existing managed copy differs; it will not be overwritten.".to_string());
        }
    }
    SkillMigrationPreviewItem {
        name: name.to_string(),
        sources: sources.iter().map(|s| s.view.clone()).collect(),
        harnesses,
        has_conflict,
        action: action.to_string(),
        detail,
    }
}

// MARK: - Migration

enum Undo {
    RemovePath(PathBuf),
    RestoreDir { path: PathBuf, backup: PathBuf },
    RestoreFile { path: PathBuf, old: Option<Vec<u8>> },
}

fn migrate_single_skill(
    db: &AppDatabase,
    env: &HostEnvironment,
    name: &str,
    sources: &[SkillSource],
) -> CoreResult<Vec<String>> {
    let root = skills_root(env);
    fs::create_dir_all(&root)?;
    let managed_dir = root.join(name);
    let canonical = &sources[0];
    let canonical_dir = canonical.canonical_dir.clone();
    let version = canonical
        .frontmatter
        .version
        .clone()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| "1".to_string());
    let mut undo: Vec<Undo> = Vec::new();

    let run = (|| -> CoreResult<Vec<String>> {
        let managed_exists = fs::symlink_metadata(&managed_dir).is_ok();
        if managed_exists {
            let source_snapshot = snapshot_dir(&canonical_dir)?;
            let managed_snapshot = snapshot_dir(&managed_dir)?;
            if source_snapshot != managed_snapshot {
                return Err(CoreError::msg(
                    "existing managed copy differs; refusing to overwrite",
                ));
            }
            let sidecar = managed_dir.join(SIDECAR_NAME);
            let old = read_optional_text(&sidecar)?;
            if old.as_deref().map(str::trim) != Some(version.as_str()) {
                atomic_write(&sidecar, version.as_bytes())?;
                undo.push(Undo::RestoreFile {
                    path: sidecar,
                    old: old.map(|s| s.into_bytes()),
                });
            }
        } else {
            let staging = root.join(format!(
                ".{name}.berth-staging-{}",
                uuid::Uuid::new_v4()
            ));
            let staging_result = (|| -> CoreResult<()> {
                copy_skill_contents(&canonical_dir, &staging)?;
                fs::write(staging.join(SIDECAR_NAME), version.as_bytes())?;
                fs::rename(&staging, &managed_dir)?;
                Ok(())
            })();
            if let Err(error) = staging_result {
                let _ = remove_path_if_exists(&staging);
                return Err(error);
            }
            undo.push(Undo::RemovePath(managed_dir.clone()));
        }

        let managed_snapshot = snapshot_dir(&managed_dir)?;
        let mut adopted_harnesses: Vec<HarnessApp> = Vec::new();
        let mut adopted_targets: HashSet<PathBuf> = HashSet::new();
        for source in sources {
            let source_snapshot = snapshot_dir(&source.canonical_dir)?;
            if source_snapshot != managed_snapshot {
                return Err(CoreError::msg("source changed during migration"));
            }
            let target = source.canonical_dir.clone();
            if adopted_targets.insert(target.clone()) {
                let sidecar = target.join(SIDECAR_NAME);
                let old = read_optional_text(&sidecar)?;
                if old.as_deref().map(str::trim) != Some(version.as_str()) {
                    let backup = HarnessBackup::backup_dir(&target)?;
                    let Some(backup) = backup else {
                        return Err(CoreError::msg(
                            "skill directory disappeared during migration",
                        ));
                    };
                    undo.push(Undo::RestoreDir {
                        path: target.clone(),
                        backup,
                    });
                    atomic_write(&sidecar, version.as_bytes())?;
                }
            }
            if !adopted_harnesses.contains(&source.view.harness) {
                adopted_harnesses.push(source.view.harness);
            }
        }
        adopted_harnesses.sort_by_key(|h| h.order());

        let mut enabled = BTreeMap::new();
        for app in HarnessApp::ALL {
            let found = sources.iter().any(|s| s.view.harness == app);
            enabled.insert(app.raw().to_string(), found);
        }
        let record = SkillRecord {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.to_string(),
            version: version.clone(),
            enabled,
        };
        save_skill(db, &record)?;

        Ok(adopted_harnesses
            .into_iter()
            .map(|h| h.raw().to_string())
            .collect())
    })();

    match run {
        Ok(adopted) => Ok(adopted),
        Err(error) => {
            rollback_undo(&undo);
            Err(error)
        }
    }
}

fn rollback_undo(undo: &[Undo]) {
    for action in undo.iter().rev() {
        match action {
            Undo::RemovePath(path) => {
                let _ = remove_path_if_exists(path);
            }
            Undo::RestoreDir { path, backup } => {
                let _ = remove_path_if_exists(path);
                let _ = copy_item(backup, path);
            }
            Undo::RestoreFile { path, old } => match old {
                Some(bytes) => {
                    let _ = atomic_write(path, bytes);
                }
                None => {
                    let _ = remove_path_if_exists(path);
                }
            },
        }
    }
}

fn read_optional_text(path: &Path) -> CoreResult<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.into()),
    }
}

fn dedupe_preserve_order(names: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for name in names {
        if seen.insert(name.clone()) {
            out.push(name);
        }
    }
    out
}

// MARK: - Directory snapshots and copying

fn snapshot_dir(root: &Path) -> CoreResult<BTreeMap<String, Option<Vec<u8>>>> {
    let mut snapshot = BTreeMap::new();
    for entry in WalkDir::new(root).follow_links(false).sort_by_file_name() {
        let entry = entry.map_err(|err| CoreError::msg(format!("walk error: {err}")))?;
        if entry.path() == root {
            continue;
        }
        let relative = match entry.path().strip_prefix(root) {
            Ok(relative) => relative.to_string_lossy().replace('\\', "/"),
            Err(_) => entry.file_name().to_string_lossy().to_string(),
        };
        if relative == SIDECAR_NAME {
            continue;
        }
        let file_type = entry.file_type();
        if file_type.is_dir() {
            snapshot.insert(format!("{relative}/"), None);
        } else if file_type.is_symlink() {
            let target = fs::read_link(entry.path())?;
            snapshot.insert(
                relative,
                Some(format!("symlink:{}", target.to_string_lossy()).into_bytes()),
            );
        } else if file_type.is_file() {
            let bytes = fs::read(entry.path())?;
            snapshot.insert(relative, Some(bytes));
        }
    }
    Ok(snapshot)
}

fn hash_snapshot(snapshot: &BTreeMap<String, Option<Vec<u8>>>) -> String {
    let mut hasher = Sha256::new();
    for (path, content) in snapshot {
        hasher.update((path.len() as u64).to_le_bytes());
        hasher.update(path.as_bytes());
        match content {
            None => hasher.update([0u8]),
            Some(bytes) => {
                hasher.update([1u8]);
                hasher.update((bytes.len() as u64).to_le_bytes());
                hasher.update(bytes);
            }
        }
    }
    hex::encode(hasher.finalize())
}

fn directories_equal(lhs: &Path, rhs: &Path) -> bool {
    match (snapshot_dir(lhs), snapshot_dir(rhs)) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

fn copy_skill_contents(source: &Path, destination: &Path) -> CoreResult<()> {
    let meta = fs::symlink_metadata(source)?;
    if !meta.is_dir() {
        return Err(CoreError::msg(format!(
            "skill source is not a directory: {}",
            path_string(source)
        )));
    }
    copy_dir_recursive(source, destination, true)?;
    Ok(())
}

fn copy_dir_recursive(source: &Path, destination: &Path, is_root: bool) -> CoreResult<()> {
    fs::create_dir_all(destination)?;
    let mut entries: Vec<PathBuf> = fs::read_dir(source)?
        .flatten()
        .map(|entry| entry.path())
        .collect();
    entries.sort();
    for entry in entries {
        let Some(name) = entry
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_string)
        else {
            continue;
        };
        if is_root && name == SIDECAR_NAME {
            continue;
        }
        let meta = fs::symlink_metadata(&entry)?;
        let target = destination.join(&name);
        if meta.file_type().is_symlink() {
            let link = fs::read_link(&entry)?;
            let _ = remove_path_if_exists(&target);
            #[cfg(unix)]
            {
                std::os::unix::fs::symlink(link, &target)?;
            }
            #[cfg(not(unix))]
            {
                let _ = link;
                return Err(CoreError::msg("symlink copy unsupported"));
            }
        } else if meta.is_dir() {
            copy_dir_recursive(&entry, &target, false)?;
        } else if meta.is_file() {
            fs::copy(&entry, &target)?;
        }
    }
    Ok(())
}

// MARK: - Frontmatter

fn parse_frontmatter(text: &str) -> Frontmatter {
    let mut result = Frontmatter::default();
    let mut lines = text.lines();
    let Some(first) = lines.next() else {
        return result;
    };
    if first.trim() != "---" {
        return result;
    }
    let mut current_key: Option<String> = None;
    let mut current_value = String::new();
    let mut current_style: Option<char> = None;

    let flush = |key: &Option<String>,
                 value: &mut String,
                 style: &mut Option<char>,
                 result: &mut Frontmatter| {
        let Some(key) = key else {
            value.clear();
            *style = None;
            return;
        };
        let raw = match style {
            Some('>') => value
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .collect::<Vec<_>>()
                .join(" "),
            Some('|') => value.trim_matches('\n').to_string(),
            _ => value.trim().to_string(),
        };
        let parsed = clean_yaml_scalar(&raw);
        if !parsed.is_empty() {
            match key.as_str() {
                "name" => result.name = Some(parsed),
                "description" => result.description = Some(parsed),
                "version" => result.version = Some(parsed),
                _ => {}
            }
        }
        value.clear();
        *style = None;
    };

    for line in lines {
        let trimmed = line.trim();
        if trimmed == "---" {
            break;
        }
        let is_indented = line.starts_with(' ') || line.starts_with('\t');
        if !is_indented {
            if let Some((key, value)) = line.split_once(':') {
                flush(
                    &current_key,
                    &mut current_value,
                    &mut current_style,
                    &mut result,
                );
                let key = key.trim().to_string();
                let raw_value = value.trim();
                if raw_value.starts_with('>') || raw_value.starts_with('|') {
                    current_key = Some(key);
                    current_style = raw_value.chars().next();
                    current_value.clear();
                } else {
                    current_key = Some(key);
                    current_style = None;
                    current_value = raw_value.to_string();
                }
            }
        } else if current_style.is_some() {
            if !current_value.is_empty() {
                current_value.push('\n');
            }
            current_value.push_str(line.trim());
        }
    }
    flush(
        &current_key,
        &mut current_value,
        &mut current_style,
        &mut result,
    );
    result
}

fn clean_yaml_scalar(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        let inner = &trimmed[1..trimmed.len() - 1];
        let mut out = String::new();
        let mut chars = inner.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('r') => out.push('\r'),
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => out.push('\\'),
                }
            } else {
                out.push(ch);
            }
        }
        return out;
    }
    if trimmed.len() >= 2 && trimmed.starts_with('\'') && trimmed.ends_with('\'') {
        return trimmed[1..trimmed.len() - 1].replace("''", "'");
    }
    trimmed.to_string()
}
