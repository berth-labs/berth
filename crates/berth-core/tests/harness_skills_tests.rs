use berth_core::db::AppDatabase;
use berth_core::environment::HostEnvironment;
use berth_core::harness::{
    HarnessApp, apply_required_skill_defaults, register_builtins, skill_set_enabled,
    skills_catalog, skills_migrate, skills_migrate_preview, skills_root,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use tempfile::TempDir;

fn make_env(home: &Path) -> HostEnvironment {
    HostEnvironment::new(home.to_path_buf(), BTreeMap::new())
}

fn write_file(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

fn symlink(target: &Path, link: &Path) {
    if let Some(parent) = link.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
}

fn skill_file(dir: &Path, content: &str) {
    write_file(&dir.join("SKILL.md"), content);
}


fn add_managed_skill(
    db: &AppDatabase,
    env: &HostEnvironment,
    name: &str,
    body: &str,
    enabled: &[HarnessApp],
) {
    let dir = skills_root(env).join(name);
    fs::create_dir_all(&dir).unwrap();
    write_file(&dir.join("SKILL.md"), body);
    write_file(&dir.join(".berth-version"), "1");
    let enabled_map: BTreeMap<String, bool> = HarnessApp::ALL
        .iter()
        .map(|app| (app.raw().to_string(), enabled.contains(app)))
        .collect();
    let enabled_json = serde_json::to_string(&enabled_map).unwrap();
    db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO skill (id, name, version, enabledJSON) VALUES (?1, ?2, '1', ?3)",
            rusqlite::params![format!("custom-{name}"), name, enabled_json],
        )?;
        Ok(())
    })
    .unwrap();
}

fn find<'a, T>(items: &'a [T], name: &str, f: impl Fn(&T) -> &str) -> Option<&'a T> {
    items.iter().find(|item| f(item) == name)
}

#[test]
fn builtins_register_without_rewriting_unchanged_and_repair_stale() {
    let temp = TempDir::new().unwrap();
    let home = temp.path();
    let db = AppDatabase::open_in_memory().unwrap();
    let env = make_env(home);
    register_builtins(&db, &env).unwrap();

    let root = skills_root(&env);
    assert_eq!(root, home.join(".berth/skills"));
    let switch_body =
        "# switch\nUse Berth as the harness manager for MCP servers and skills.";
    let ultracontext_body = "# ultracontext\nUse the UltraContext MCP tools `list_contexts`, `get_context_messages`, and `get_recent_activity` to share context across harnesses.\nDo not embed API keys in prompts or files.";
    assert_eq!(
        fs::read_to_string(root.join("switch/SKILL.md")).unwrap(),
        switch_body
    );
    assert_eq!(
        fs::read_to_string(root.join("ultracontext/SKILL.md")).unwrap(),
        ultracontext_body
    );
    for name in ["switch", "ultracontext"] {
        assert_eq!(
            fs::read_to_string(root.join(name).join(".berth-version")).unwrap(),
            "1"
        );
    }

    let catalog = skills_catalog(&db, &env).unwrap();
    assert_eq!(
        catalog
            .managed
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>(),
        vec!["switch", "ultracontext"]
    );
    for skill in &catalog.managed {
        assert_eq!(skill.version, "1");
        assert_eq!(skill.enabled.len(), 6);
        assert!(skill.enabled.values().all(|v| *v));
        assert!(skill.source_harnesses.is_empty());
        assert!(skill.required);
        assert_eq!(skill.managed_path, root.join(&skill.name).to_string_lossy());
    }
    let value = serde_json::to_value(&catalog).unwrap();
    assert_eq!(value["managed"][0]["required"], true);

    let skill_file = root.join("switch/SKILL.md");
    let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    fs::File::options()
        .write(true)
        .open(&skill_file)
        .unwrap()
        .set_modified(old)
        .unwrap();
    register_builtins(&db, &env).unwrap();
    let modified = fs::metadata(&skill_file).unwrap().modified().unwrap();
    assert_eq!(modified, old, "unchanged builtins must not be rewritten");

    write_file(&skill_file, "stale external edit");
    register_builtins(&db, &env).unwrap();
    assert_eq!(fs::read_to_string(&skill_file).unwrap(), switch_body);
    assert_eq!(
        fs::read_to_string(root.join("switch/.berth-version")).unwrap(),
        "1"
    );

    // Catalog JSON field names are camelCase for the frontend.
    let value = serde_json::to_value(skills_catalog(&db, &env).unwrap()).unwrap();
    assert!(value.get("brokenLinks").is_some());
    assert!(value.get("installedHarnesses").is_some());
    assert!(value["managed"][0].get("sourceHarnesses").is_some());
    assert!(value["managed"][0].get("managedPath").is_some());
}

#[test]
fn discovery_validates_symlinks_broken_links_dedupes_and_detects_conflicts() {
    let temp = TempDir::new().unwrap();
    let home = temp.path();
    let db = AppDatabase::open_in_memory().unwrap();
    let env = make_env(home);

    let shared_target = home.join(".agents/skills/shared");
    skill_file(
        &shared_target,
        "---\nname: shared\ndescription: \"Shared skill description\"\nversion: \"2\"\n---\n# Shared\n",
    );
    write_file(&shared_target.join("notes/extra.md"), "extra");
    let shared_resolved = fs::canonicalize(&shared_target).unwrap();
    symlink(&shared_target, &home.join(".claude/skills/shared"));
    symlink(&shared_target, &home.join(".codex/skills/shared"));

    skill_file(&home.join(".claude/skills/real"), "# real\n");
    skill_file(&home.join(".cursor/skills-cursor/lower"), "# lowercase\n");
    skill_file(
        &home.join(".claude/skills/ag-legacy"),
        "# legacy antigravity root is not scanned for claude\n",
    );
    skill_file(
        &home.join(".gemini/config/skills/ag-config"),
        "# ag config\n",
    );
    skill_file(
        &home.join(".gemini/antigravity/skills/ag-legacy"),
        "# ag legacy\n",
    );
    skill_file(&home.join(".config/opencode/skills/oc"), "# oc\n");
    skill_file(&home.join(".zcode/skills/zc"), "# zc\n");

    // Identical copies in two harnesses share a hash and are not conflicts.
    let same = "---\nversion: 1\n---\n# same copy\n";
    skill_file(&home.join(".claude/skills/samecopy"), same);
    write_file(&home.join(".claude/skills/samecopy/ref.txt"), "identical");
    skill_file(&home.join(".codex/skills/samecopy"), same);
    write_file(&home.join(".codex/skills/samecopy/ref.txt"), "identical");

    // Conflicting copies across harnesses.
    skill_file(&home.join(".claude/skills/conflict"), "# version A\n");
    skill_file(&home.join(".zcode/skills/conflict"), "# version B\n");

    // Invalid and hidden entries.
    write_file(
        &home.join(".claude/skills/invalid/README.md"),
        "no skill md",
    );
    skill_file(&home.join(".codex/skills/.system/hidden"), "# hidden");
    skill_file(&home.join(".claude/skills/.hidden"), "# hidden");

    let empty_target = home.join("some-dir");
    fs::create_dir_all(&empty_target).unwrap();
    symlink(&empty_target, &home.join(".claude/skills/empty-link"));

    // Dangling links are reported, never listed as skills.
    let missing_one = home.join(".agents/skills/missing-one");
    let missing_two = home.join(".agents/skills/missing-two");
    symlink(&missing_one, &home.join(".claude/skills/broken-claude"));
    symlink(&missing_two, &home.join(".cursor/skills/broken-cursor"));

    let catalog = skills_catalog(&db, &env).unwrap();
    let names: Vec<&str> = catalog.unmanaged.iter().map(|s| s.name.as_str()).collect();
    for expected in [
        "shared",
        "real",
        "lower",
        "samecopy",
        "conflict",
        "ag-config",
        "ag-legacy",
        "oc",
        "zc",
    ] {
        assert!(names.contains(&expected), "missing {expected} in {names:?}");
    }
    for absent in [
        "invalid",
        "hidden",
        "empty-link",
        "broken-claude",
        "broken-cursor",
    ] {
        assert!(!names.contains(&absent), "{absent} should not be a skill");
    }

    let shared = find(&catalog.unmanaged, "shared", |s| &s.name).unwrap();
    assert_eq!(
        shared.description.as_deref(),
        Some("Shared skill description")
    );
    assert_eq!(shared.version.as_deref(), Some("2"));
    assert_eq!(
        shared.harnesses,
        vec![HarnessApp::ClaudeCode, HarnessApp::Codex]
    );
    assert_eq!(shared.sources.len(), 2);
    assert!(!shared.has_conflict);
    assert!(shared.sources.iter().all(|s| s.is_symlink && s.valid));
    assert!(shared
        .sources
        .iter()
        .all(|s| s.resolved_path.as_deref() == Some(shared_resolved.to_string_lossy().as_ref())));
    let first_hash = shared.sources[0].content_hash.clone().unwrap();
    assert!(
        shared
            .sources
            .iter()
            .all(|s| s.content_hash.as_deref() == Some(first_hash.as_str()))
    );

    let real = find(&catalog.unmanaged, "real", |s| &s.name).unwrap();
    assert_eq!(real.harnesses, vec![HarnessApp::ClaudeCode]);
    assert!(!real.sources[0].is_symlink);
    assert_eq!(
        real.sources[0].path,
        home.join(".claude/skills/real").to_string_lossy()
    );

    let lower = find(&catalog.unmanaged, "lower", |s| &s.name).unwrap();
    assert_eq!(lower.harnesses, vec![HarnessApp::Cursor]);

    let samecopy = find(&catalog.unmanaged, "samecopy", |s| &s.name).unwrap();
    assert!(!samecopy.has_conflict);
    assert_eq!(samecopy.sources.len(), 2);
    assert_eq!(
        samecopy.sources[0].content_hash,
        samecopy.sources[1].content_hash
    );

    let conflict = find(&catalog.unmanaged, "conflict", |s| &s.name).unwrap();
    assert!(conflict.has_conflict);
    assert_eq!(
        conflict.harnesses,
        vec![HarnessApp::ClaudeCode, HarnessApp::Zcode]
    );
    assert_ne!(
        conflict.sources[0].content_hash,
        conflict.sources[1].content_hash
    );

    let ag_legacy = find(&catalog.unmanaged, "ag-legacy", |s| &s.name).unwrap();
    // ag-legacy also exists in claude in this fixture; make sure antigravity source is present.
    assert!(ag_legacy.harnesses.contains(&HarnessApp::Antigravity));
    let ag_config = find(&catalog.unmanaged, "ag-config", |s| &s.name).unwrap();
    assert_eq!(ag_config.harnesses, vec![HarnessApp::Antigravity]);

    assert_eq!(catalog.broken_links.len(), 2);
    let broken_claude = catalog
        .broken_links
        .iter()
        .find(|b| b.name == "broken-claude")
        .unwrap();
    assert_eq!(broken_claude.harness, HarnessApp::ClaudeCode);
    assert_eq!(
        broken_claude.link_path,
        home.join(".claude/skills/broken-claude").to_string_lossy()
    );
    assert_eq!(
        broken_claude.target.as_deref(),
        Some(missing_one.to_string_lossy().as_ref())
    );
    let broken_cursor = catalog
        .broken_links
        .iter()
        .find(|b| b.name == "broken-cursor")
        .unwrap();
    assert_eq!(broken_cursor.harness, HarnessApp::Cursor);
    assert_eq!(
        broken_cursor.target.as_deref(),
        Some(missing_two.to_string_lossy().as_ref())
    );

    // Catalog discovery does not mutate harness folders (no sidecars added).
    assert!(
        !home
            .join(".claude/skills/shared/.berth-version")
            .exists()
    );
    assert!(
        !home
            .join(".claude/skills/real/.berth-version")
            .exists()
    );
    assert!(!shared_target.join(".berth-version").exists());

    let value = serde_json::to_value(&catalog).unwrap();
    let unmanaged_json = &value["unmanaged"];
    assert!(
        unmanaged_json
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s.get("hasConflict").is_some())
    );
    assert!(value["brokenLinks"].is_array());
    assert!(value["installedHarnesses"].is_array());
}

#[test]
fn toggle_installs_only_installed_and_never_clobbers_unmanaged_skill() {
    // Only Claude is installed; only its skill folder is touched.
    let temp = TempDir::new().unwrap();
    let home = temp.path();
    fs::create_dir_all(home.join(".claude")).unwrap();
    let db = AppDatabase::open_in_memory().unwrap();
    let env = make_env(home);
    let catalog = skills_catalog(&db, &env).unwrap();
    apply_required_skill_defaults(&db, &env).unwrap();
    for name in ["switch", "ultracontext"] {
        let dir = home.join(".claude/skills").join(name);
        assert!(dir.join("SKILL.md").is_file());
        assert_eq!(
            fs::read_to_string(dir.join(".berth-version")).unwrap(),
            "1"
        );
    }
    for path in [".codex", ".config", ".zcode", ".gemini", ".cursor"] {
        assert!(!home.join(path).exists(), "{path} must not be created");
    }
    assert!(catalog.installed_harnesses == vec![HarnessApp::ClaudeCode]);
    let ultracontext_id = find(&catalog.managed, "ultracontext", |s| &s.name)
        .unwrap()
        .id
        .clone();
    let locked = skill_set_enabled(&db, &env, &ultracontext_id, HarnessApp::ClaudeCode, false)
        .unwrap_err();
    assert!(locked.to_string().contains("required"), "{locked}");

    // Sidecar-less user skill is never overwritten or removed.
    let temp2 = TempDir::new().unwrap();
    let home2 = temp2.path();
    fs::create_dir_all(home2.join(".claude/skills/switch")).unwrap();
    write_file(&home2.join(".claude/skills/switch/SKILL.md"), "user edited");
    let db2 = AppDatabase::open_in_memory().unwrap();
    let env2 = make_env(home2);
    skills_catalog(&db2, &env2).unwrap();
    apply_required_skill_defaults(&db2, &env2).unwrap();
    assert_eq!(
        fs::read_to_string(home2.join(".claude/skills/switch/SKILL.md")).unwrap(),
        "user edited"
    );
    assert!(
        !home2
            .join(".claude/skills/switch/.berth-version")
            .exists()
    );
    let backups: Vec<_> = fs::read_dir(home2.join(".claude/skills"))
        .unwrap()
        .flatten()
        .filter(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            name.starts_with(".switch.berth-") && name.ends_with(".bak")
        })
        .collect();
    assert!(backups.is_empty());
}

#[test]
fn managed_skill_install_backs_up_prior_copy_and_skips_unchanged() {
    let temp = TempDir::new().unwrap();
    let home = temp.path();
    fs::create_dir_all(home.join(".claude")).unwrap();
    let db = AppDatabase::open_in_memory().unwrap();
    let env = make_env(home);
    let catalog = skills_catalog(&db, &env).unwrap();
    assert_eq!(catalog.managed.len(), 2);
    add_managed_skill(&db, &env, "demo-skill", "v1", &[]);
    let catalog = skills_catalog(&db, &env).unwrap();
    let demo_id = find(&catalog.managed, "demo-skill", |s| &s.name)
        .unwrap()
        .id
        .clone();
    skill_set_enabled(&db, &env, &demo_id, HarnessApp::ClaudeCode, true).unwrap();

    let destination = home.join(".claude/skills/demo-skill");
    assert_eq!(
        fs::read_to_string(destination.join("SKILL.md")).unwrap(),
        "v1"
    );
    write_file(&destination.join("SKILL.md"), "previous managed copy");
    write_file(
        &skills_root(&env).join("demo-skill/SKILL.md"),
        "updated source body",
    );
    skill_set_enabled(&db, &env, &demo_id, HarnessApp::ClaudeCode, true).unwrap();
    assert_eq!(
        fs::read_to_string(destination.join("SKILL.md")).unwrap(),
        "updated source body"
    );
    let backups: Vec<PathBuf> = fs::read_dir(home.join(".claude/skills"))
        .unwrap()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with(".demo-skill.berth-") && name.ends_with(".bak") {
                Some(entry.path())
            } else {
                None
            }
        })
        .collect();
    assert_eq!(backups.len(), 1);
    assert_eq!(
        fs::read_to_string(backups[0].join("SKILL.md")).unwrap(),
        "previous managed copy"
    );

    // Second apply with identical source and sidecar creates no new backup.
    skill_set_enabled(&db, &env, &demo_id, HarnessApp::ClaudeCode, true).unwrap();
    let backups_after: Vec<_> = fs::read_dir(home.join(".claude/skills"))
        .unwrap()
        .flatten()
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            name.starts_with(".demo-skill.berth-") && name.ends_with(".bak")
        })
        .collect();
    assert_eq!(backups_after.len(), 1);

    // Disabling removes only the managed copy and keeps a backup.
    skill_set_enabled(&db, &env, &demo_id, HarnessApp::ClaudeCode, false).unwrap();
    assert!(!destination.exists());
    let backups_disabled: Vec<_> = fs::read_dir(home.join(".claude/skills"))
        .unwrap()
        .flatten()
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            name.starts_with(".demo-skill.berth-") && name.ends_with(".bak")
        })
        .collect();
    assert_eq!(backups_disabled.len(), 2);
}

#[test]
fn apply_rolls_back_earlier_harnesses_and_leaves_destination_untouched_on_failure() {
    // Earlier Claude replacement is rolled back when Codex skills directory is a file.
    let temp = TempDir::new().unwrap();
    let home = temp.path();
    fs::create_dir_all(home.join(".claude/skills/demo-skill")).unwrap();
    fs::create_dir_all(home.join(".codex")).unwrap();
    write_file(&home.join(".codex/skills"), "not a directory");
    let existing = home.join(".claude/skills/demo-skill");
    write_file(&existing.join("SKILL.md"), "existing managed copy");
    write_file(&existing.join(".berth-version"), "1");
    let db = AppDatabase::open_in_memory().unwrap();
    let env = make_env(home);
    let catalog = skills_catalog(&db, &env).unwrap();
    assert_eq!(catalog.managed.len(), 2);
    add_managed_skill(&db, &env, "demo-skill", "updated body", &[HarnessApp::ClaudeCode]);
    let catalog = skills_catalog(&db, &env).unwrap();
    let demo_id = find(&catalog.managed, "demo-skill", |s| &s.name)
        .unwrap()
        .id
        .clone();
    let error = skill_set_enabled(&db, &env, &demo_id, HarnessApp::ClaudeCode, true);
    assert!(error.is_err());
    assert_eq!(
        fs::read_to_string(existing.join("SKILL.md")).unwrap(),
        "existing managed copy"
    );
    assert_eq!(
        fs::read_to_string(home.join(".codex/skills")).unwrap(),
        "not a directory"
    );

    // Missing managed source leaves an existing destination untouched.
    let temp2 = TempDir::new().unwrap();
    let home2 = temp2.path();
    fs::create_dir_all(home2.join(".claude/skills/missing-source")).unwrap();
    write_file(
        &home2.join(".claude/skills/missing-source/SKILL.md"),
        "keep me",
    );
    write_file(
        &home2.join(".claude/skills/missing-source/.berth-version"),
        "1",
    );
    let db2 = AppDatabase::open_in_memory().unwrap();
    let env2 = make_env(home2);
    let enabled =
        serde_json::to_string(&BTreeMap::from([("claude-code".to_string(), true)])).unwrap();
    db2.with_conn(|conn| {
        conn.execute(
            "INSERT INTO skill (id, name, version, enabledJSON) VALUES ('missing','missing-source','1',?1)",
            rusqlite::params![enabled],
        )?;
        Ok(())
    })
    .unwrap();
    let missing_id = skills_catalog(&db2, &env2)
        .unwrap()
        .managed
        .into_iter()
        .find(|s| s.name == "missing-source")
        .unwrap()
        .id;
    let error = skill_set_enabled(&db2, &env2, &missing_id, HarnessApp::ClaudeCode, true);
    assert!(error.is_err());
    assert_eq!(
        fs::read_to_string(home2.join(".claude/skills/missing-source/SKILL.md")).unwrap(),
        "keep me"
    );
    assert!(!home2.join(".claude/skills/switch").exists());
}

#[test]
fn skill_backups_are_unique_and_bounded() {
    let temp = TempDir::new().unwrap();
    let home = temp.path();
    fs::create_dir_all(home.join(".claude")).unwrap();
    let db = AppDatabase::open_in_memory().unwrap();
    let env = make_env(home);
    let catalog = skills_catalog(&db, &env).unwrap();
    assert_eq!(catalog.managed.len(), 2);
    add_managed_skill(&db, &env, "demo-skill", "body", &[HarnessApp::ClaudeCode]);
    let catalog = skills_catalog(&db, &env).unwrap();
    let demo_id = find(&catalog.managed, "demo-skill", |s| &s.name)
        .unwrap()
        .id
        .clone();
    skill_set_enabled(&db, &env, &demo_id, HarnessApp::ClaudeCode, true).unwrap();

    let source = skills_root(&env).join("demo-skill/SKILL.md");
    for index in 0..12 {
        write_file(&source, &format!("body {index}"));
        skill_set_enabled(&db, &env, &demo_id, HarnessApp::ClaudeCode, true).unwrap();
    }
    let backups: Vec<_> = fs::read_dir(home.join(".claude/skills"))
        .unwrap()
        .flatten()
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            name.starts_with(".demo-skill.berth-") && name.ends_with(".bak")
        })
        .collect();
    assert_eq!(backups.len(), 10);
    assert!(home.join(".claude/skills/demo-skill/SKILL.md").is_file());
    assert_eq!(
        fs::read_to_string(home.join(".claude/skills/demo-skill/SKILL.md")).unwrap(),
        "body 11"
    );
}

#[test]
fn migration_creates_adopts_skips_conflicts_broken_and_is_idempotent() {
    let temp = TempDir::new().unwrap();
    let home = temp.path();
    let db = AppDatabase::open_in_memory().unwrap();
    let env = make_env(home);

    // Alpha is shared through ~/.agents via symlinks in Claude and Codex.
    let alpha_target = home.join(".agents/skills/alpha");
    skill_file(
        &alpha_target,
        "---\nname: alpha\ndescription: Alpha skill\nversion: \"2\"\n---\n# alpha\n",
    );
    write_file(&alpha_target.join("references/ref.txt"), "ref");
    symlink(&alpha_target, &home.join(".claude/skills/alpha"));
    symlink(&alpha_target, &home.join(".codex/skills/alpha"));

    // Beta conflicts across two harnesses.
    skill_file(&home.join(".claude/skills/beta"), "# beta A\n");
    skill_file(&home.join(".cursor/skills/beta"), "# beta B\n");

    // Gamma has an existing identical managed directory (adopt).
    skill_file(&home.join(".berth/skills/gamma"), "# gamma body\n");
    write_file(&home.join(".berth/skills/gamma/ref.txt"), "g");
    skill_file(&home.join(".claude/skills/gamma"), "# gamma body\n");
    write_file(&home.join(".claude/skills/gamma/ref.txt"), "g");

    // Delta has a differing managed directory (conflict, never overwrite).
    skill_file(&home.join(".berth/skills/delta"), "# managed delta\n");
    skill_file(&home.join(".claude/skills/delta"), "# source delta\n");

    // Broken links are counted but never migrated.
    symlink(
        &home.join(".agents/skills/missing-one"),
        &home.join(".zcode/skills/dangling-one"),
    );
    symlink(
        &home.join(".agents/skills/missing-two"),
        &home.join(".cursor/skills-cursor/dangling-two"),
    );

    let catalog = skills_catalog(&db, &env).unwrap();
    assert_eq!(catalog.broken_links.len(), 2);
    let alpha = find(&catalog.unmanaged, "alpha", |s| &s.name).unwrap();
    assert_eq!(alpha.description.as_deref(), Some("Alpha skill"));
    assert_eq!(alpha.version.as_deref(), Some("2"));
    assert_eq!(
        alpha.harnesses,
        vec![HarnessApp::ClaudeCode, HarnessApp::Codex]
    );
    assert!(!alpha.has_conflict);
    assert!(
        find(&catalog.unmanaged, "beta", |s| &s.name)
            .unwrap()
            .has_conflict
    );

    let preview = skills_migrate_preview(&db, &env, None).unwrap();
    let actions: BTreeMap<String, String> = preview
        .items
        .iter()
        .map(|item| (item.name.clone(), item.action.clone()))
        .collect();
    assert_eq!(actions.get("alpha").map(String::as_str), Some("create"));
    assert_eq!(actions.get("beta").map(String::as_str), Some("conflict"));
    assert_eq!(actions.get("delta").map(String::as_str), Some("conflict"));
    assert_eq!(actions.get("gamma").map(String::as_str), Some("adopt"));
    assert_eq!(
        preview.conflicts,
        vec!["beta".to_string(), "delta".to_string()]
    );
    assert_eq!(preview.broken_count, 2);
    assert_eq!(preview.total_valid, 2);
    let preview_value = serde_json::to_value(&preview).unwrap();
    assert!(preview_value["items"][0].get("hasConflict").is_some());
    assert!(preview_value.get("brokenCount").is_some());
    assert!(preview_value.get("totalValid").is_some());

    let selected_preview = skills_migrate_preview(
        &db,
        &env,
        Some(vec!["beta".to_string(), "missing".to_string()]),
    )
    .unwrap();
    assert_eq!(selected_preview.items.len(), 2);
    assert_eq!(selected_preview.items[0].action, "conflict");
    assert_eq!(selected_preview.items[1].action, "skip");
    assert!(selected_preview.items[1].sources.is_empty());
    assert_eq!(selected_preview.total_valid, 0);

    let result = skills_migrate(&db, &env, None).unwrap();
    assert_eq!(
        result.migrated,
        vec!["alpha".to_string(), "gamma".to_string()]
    );
    assert_eq!(
        result.skipped_conflicts,
        vec!["beta".to_string(), "delta".to_string()]
    );
    assert_eq!(result.skipped_broken, 2);
    assert!(result.failed.is_empty());
    assert_eq!(
        result.adopted_harnesses.get("alpha").unwrap(),
        &vec!["claude-code".to_string(), "codex".to_string()]
    );
    assert_eq!(
        result.adopted_harnesses.get("gamma").unwrap(),
        &vec!["claude-code".to_string()]
    );
    let result_value = serde_json::to_value(&result).unwrap();
    assert!(result_value.get("adoptedHarnesses").is_some());
    assert!(result_value.get("skippedConflicts").is_some());
    assert!(result_value.get("skippedBroken").is_some());

    let root = skills_root(&env);
    // Alpha copied (not symlinked) into managed root, with nested contents and version sidecar.
    assert!(root.join("alpha/SKILL.md").is_file());
    assert_eq!(
        fs::read_to_string(root.join("alpha/SKILL.md")).unwrap(),
        fs::read_to_string(alpha_target.join("SKILL.md")).unwrap()
    );
    assert_eq!(
        fs::read_to_string(root.join("alpha/references/ref.txt")).unwrap(),
        "ref"
    );
    assert!(
        !fs::symlink_metadata(root.join("alpha"))
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        fs::read_to_string(root.join("alpha/.berth-version")).unwrap(),
        "2"
    );
    assert!(root.join("gamma/SKILL.md").is_file());
    assert_eq!(
        fs::read_to_string(root.join("gamma/SKILL.md")).unwrap(),
        "# gamma body\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("gamma/.berth-version")).unwrap(),
        "1"
    );
    assert!(!root.join("beta").exists());
    assert_eq!(
        fs::read_to_string(root.join("delta/SKILL.md")).unwrap(),
        "# managed delta\n"
    );

    // Source copies matching the managed copy were adopted with backups + sidecars.
    assert_eq!(
        fs::read_to_string(alpha_target.join(".berth-version")).unwrap(),
        "2"
    );
    assert_eq!(
        fs::read_to_string(home.join(".claude/skills/gamma/.berth-version")).unwrap(),
        "1"
    );
    assert!(
        !home
            .join(".claude/skills/beta/.berth-version")
            .exists()
    );
    assert!(
        !home
            .join(".claude/skills/delta/.berth-version")
            .exists()
    );
    let agent_backups: Vec<_> = fs::read_dir(home.join(".agents/skills"))
        .unwrap()
        .flatten()
        .filter(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            name.starts_with(".alpha.berth-") && name.ends_with(".bak")
        })
        .collect();
    assert_eq!(agent_backups.len(), 1);
    let gamma_backups: Vec<_> = fs::read_dir(home.join(".claude/skills"))
        .unwrap()
        .flatten()
        .filter(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            name.starts_with(".gamma.berth-") && name.ends_with(".bak")
        })
        .collect();
    assert_eq!(gamma_backups.len(), 1);

    // DB rows and enabled maps.
    let (alpha_version, alpha_enabled_json): (String, String) = db
        .with_conn(|conn| {
            Ok(conn.query_row(
                "SELECT version, enabledJSON FROM skill WHERE name = 'alpha'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?)
        })
        .unwrap();
    assert_eq!(alpha_version, "2");
    let alpha_enabled: BTreeMap<String, bool> = serde_json::from_str(&alpha_enabled_json).unwrap();
    assert_eq!(alpha_enabled.get("claude-code"), Some(&true));
    assert_eq!(alpha_enabled.get("codex"), Some(&true));
    assert_eq!(alpha_enabled.get("cursor"), Some(&false));

    // Idempotency: second run sees only conflicts and does not duplicate data.
    let second = skills_migrate(&db, &env, None).unwrap();
    assert!(second.migrated.is_empty());
    assert_eq!(
        second.skipped_conflicts,
        vec!["beta".to_string(), "delta".to_string()]
    );
    assert_eq!(second.skipped_broken, 2);
    assert!(second.failed.is_empty());
    let alpha_rows: i64 = db
        .with_conn(|conn| {
            Ok(conn.query_row(
                "SELECT COUNT(*) FROM skill WHERE name = 'alpha'",
                [],
                |row| row.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(alpha_rows, 1);
    let second_alpha_backups = fs::read_dir(home.join(".agents/skills"))
        .unwrap()
        .flatten()
        .filter(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            name.starts_with(".alpha.berth-") && name.ends_with(".bak")
        })
        .count();
    assert_eq!(second_alpha_backups, 1);

    let managed_catalog = skills_catalog(&db, &env).unwrap();
    let managed_names: Vec<&str> = managed_catalog
        .managed
        .iter()
        .map(|s| s.name.as_str())
        .collect();
    assert!(managed_names.contains(&"alpha"));
    assert!(managed_names.contains(&"gamma"));
    let unmanaged_names: Vec<&str> = managed_catalog
        .unmanaged
        .iter()
        .map(|s| s.name.as_str())
        .collect();
    assert!(!unmanaged_names.contains(&"alpha"));
    assert!(!unmanaged_names.contains(&"gamma"));
    assert!(unmanaged_names.contains(&"beta"));
    assert!(unmanaged_names.contains(&"delta"));

    let explicit_conflict = skills_migrate(&db, &env, Some(vec!["beta".to_string()])).unwrap();
    assert!(explicit_conflict.migrated.is_empty());
    assert_eq!(explicit_conflict.skipped_conflicts, vec!["beta"]);
    let explicit_missing =
        skills_migrate(&db, &env, Some(vec!["does-not-exist".to_string()])).unwrap();
    assert_eq!(explicit_missing.failed.len(), 1);
    assert_eq!(explicit_missing.failed[0].name, "does-not-exist");
    let explicit_managed = skills_migrate(&db, &env, Some(vec!["alpha".to_string()])).unwrap();
    assert!(explicit_managed.migrated.is_empty());
    assert!(explicit_managed.failed.is_empty());
}

#[test]
fn migration_rolls_back_managed_copy_when_adoption_fails() {
    let temp = TempDir::new().unwrap();
    let home = temp.path();
    let db = AppDatabase::open_in_memory().unwrap();
    let env = make_env(home);

    let source_dir = home.join(".claude/skills/rollback");
    skill_file(&source_dir, "# rollback body\n");
    // A directory at the sidecar path makes adoption fail while writing the sidecar.
    fs::create_dir_all(source_dir.join(".berth-version")).unwrap();

    let preview = skills_migrate_preview(&db, &env, Some(vec!["rollback".to_string()])).unwrap();
    assert_eq!(preview.items[0].action, "create");

    let result = skills_migrate(&db, &env, Some(vec!["rollback".to_string()])).unwrap();
    assert!(result.migrated.is_empty());
    assert_eq!(result.failed.len(), 1);
    assert_eq!(result.failed[0].name, "rollback");
    assert!(!skills_root(&env).join("rollback").exists());
    let rows: i64 = db
        .with_conn(|conn| {
            Ok(conn.query_row(
                "SELECT COUNT(*) FROM skill WHERE name = 'rollback'",
                [],
                |row| row.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(rows, 0);
    // Source harness copy was not modified.
    assert!(source_dir.join(".berth-version").is_dir());
    assert_eq!(
        fs::read_to_string(source_dir.join("SKILL.md")).unwrap(),
        "# rollback body\n"
    );
    // Still available for a later retry after the problem is fixed.
    let preview_after =
        skills_migrate_preview(&db, &env, Some(vec!["rollback".to_string()])).unwrap();
    assert_eq!(preview_after.items[0].action, "create");
}
