use chrono::{TimeZone, Utc};
use berth_core::context::{
    copy_instruction, discover, preview, redacted_outline, trimming_incomplete_utf8,
};
use berth_core::{AgentKind, ContextFile, ContextKind, HostEnvironment};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use tempfile::tempdir;

fn write_file(path: &Path, contents: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, contents).unwrap();
}

fn context_file(path: &Path, display_name: &str, kind: ContextKind) -> ContextFile {
    ContextFile {
        path: path.to_string_lossy().to_string(),
        display_name: display_name.to_string(),
        agent: match kind {
            ContextKind::Settings => Some(AgentKind::ClaudeCode),
            ContextKind::Configuration => Some(AgentKind::OpenCode),
            _ => Some(AgentKind::ClaudeCode),
        },
        kind,
        project_path: None,
        size_bytes: fs::metadata(path).map(|m| m.len() as i64).unwrap_or(0),
        modified_at: None,
    }
}

#[test]
fn discovers_global_project_memory_and_rule_context_files() {
    let root = tempdir().unwrap();
    let home = root.path().join("home");
    fs::create_dir_all(&home).unwrap();

    let claude_root = root.path().join("claude");
    write_file(&claude_root.join("CLAUDE.md"), "# Global Claude\n");
    write_file(&claude_root.join("settings.json"), "{\"enabled\":true}\n");
    write_file(
        &claude_root.join("projects/-Users-me-app/memory/notes.md"),
        "# Memory\n",
    );
    write_file(
        &claude_root.join("projects/-Users-me-app/memory/.hidden.md"),
        "skip\n",
    );
    write_file(
        &claude_root.join("projects/-Users-me-app/memory/not-markdown.txt"),
        "skip\n",
    );
    write_file(
        &claude_root.join("projects/.hidden-project/memory/ignored.md"),
        "skip\n",
    );

    let xdg = root.path().join("xdg");
    write_file(&xdg.join("opencode/AGENTS.md"), "# Global agents\n");
    write_file(
        &xdg.join("opencode/opencode.json"),
        "{\"theme\":\"dark\"}\n",
    );

    let project = root.path().join("project");
    write_file(&project.join("CLAUDE.md"), "# Claude rules\n");
    write_file(&project.join("CLAUDE.local.md"), "# Local claude\n");
    write_file(&project.join(".claude/CLAUDE.md"), "# Nested claude\n");
    write_file(&project.join("AGENTS.md"), "# Agent rules\n");
    write_file(&project.join("opencode.json"), "{}\n");
    write_file(&project.join("opencode.jsonc"), "// comment\n{}\n");
    write_file(&project.join(".claude/rules/style.md"), "# Style\n");
    write_file(&project.join(".claude/rules/.hidden.md"), "skip\n");
    write_file(&project.join(".claude/rules/notes.txt"), "skip\n");

    let mut variables = BTreeMap::new();
    variables.insert(
        "XDG_CONFIG_HOME".to_string(),
        xdg.to_string_lossy().to_string(),
    );
    let environment = HostEnvironment::new(home, variables);
    let project_path = project.to_string_lossy().to_string();
    let files = discover(
        &environment,
        Some(&claude_root),
        &[project_path.clone(), project_path.clone()],
    );

    let names: Vec<String> = files.iter().map(|file| file.display_name.clone()).collect();
    for expected in [
        "CLAUDE.md",
        "settings.json",
        "AGENTS.md",
        "opencode.json",
        "opencode.jsonc",
        "CLAUDE.local.md",
        ".claude/CLAUDE.md",
        "style.md",
        "notes.md",
    ] {
        assert!(names.contains(&expected.to_string()), "missing {expected}");
    }
    assert!(!names.contains(&"ignored.md".to_string()));
    assert!(!names.contains(&".hidden.md".to_string()));
    assert!(!names.contains(&"not-markdown.txt".to_string()));
    assert!(!names.contains(&"notes.txt".to_string()));
    assert_eq!(
        files
            .iter()
            .filter(|file| file.display_name == "opencode.jsonc"
                && file.project_path.as_deref() == Some(project_path.as_str()))
            .count(),
        1
    );

    // Duplicate project paths are deduplicated.
    assert_eq!(
        files
            .iter()
            .filter(
                |file| file.project_path.as_deref() == Some(project_path.as_str())
                    && file.display_name == "CLAUDE.md"
            )
            .count(),
        1
    );

    let global_claude = files
        .iter()
        .find(|file| {
            file.project_path.is_none()
                && file.display_name == "CLAUDE.md"
                && file
                    .path
                    .starts_with(claude_root.to_string_lossy().as_ref())
        })
        .unwrap();
    assert_eq!(global_claude.agent, Some(AgentKind::ClaudeCode));
    assert_eq!(global_claude.kind, ContextKind::Instructions);
    assert!(global_claude.size_bytes > 0);
    assert!(global_claude.modified_at.is_some());
    assert!(global_claude.is_copyable_instruction());

    let global_opencode = files
        .iter()
        .find(|file| file.project_path.is_none() && file.display_name == "AGENTS.md")
        .unwrap();
    assert_eq!(global_opencode.agent, Some(AgentKind::OpenCode));
    assert_eq!(global_opencode.kind, ContextKind::Instructions);

    let memory = files
        .iter()
        .find(|file| file.kind == ContextKind::Memory)
        .unwrap();
    assert_eq!(memory.display_name, "notes.md");
    assert_eq!(memory.agent, Some(AgentKind::ClaudeCode));
    assert_eq!(memory.project_path.as_deref(), Some("-Users-me-app"));

    let rule = files
        .iter()
        .find(|file| file.kind == ContextKind::Rule)
        .unwrap();
    assert_eq!(rule.display_name, "style.md");
    assert_eq!(rule.agent, Some(AgentKind::ClaudeCode));
    assert_eq!(rule.project_path.as_deref(), Some(project_path.as_str()));
    assert!(!rule.is_copyable_instruction());

    let project_claude = files
        .iter()
        .find(|file| {
            file.project_path.as_deref() == Some(project_path.as_str())
                && file.display_name == "CLAUDE.md"
        })
        .unwrap();
    assert_eq!(project_claude.agent, Some(AgentKind::ClaudeCode));
    let project_agents = files
        .iter()
        .find(|file| {
            file.project_path.as_deref() == Some(project_path.as_str())
                && file.display_name == "AGENTS.md"
        })
        .unwrap();
    assert_eq!(project_agents.agent, Some(AgentKind::OpenCode));
    let nested = files
        .iter()
        .find(|file| file.display_name == ".claude/CLAUDE.md")
        .unwrap();
    assert_eq!(nested.agent, Some(AgentKind::ClaudeCode));

    // Output is sorted by (projectPath, kind raw value, displayName).
    let kind_raw = |kind: ContextKind| match kind {
        ContextKind::Configuration => "configuration",
        ContextKind::Instructions => "instructions",
        ContextKind::Memory => "memory",
        ContextKind::Rule => "rule",
        ContextKind::Settings => "settings",
    };
    let keys: Vec<(&str, &str, &str)> = files
        .iter()
        .map(|file| {
            (
                file.project_path.as_deref().unwrap_or(""),
                kind_raw(file.kind),
                file.display_name.as_str(),
            )
        })
        .collect();
    let mut sorted = keys.clone();
    sorted.sort();
    assert_eq!(keys, sorted);
}

#[test]
fn settings_preview_never_reveals_secret_values() {
    let root = tempdir().unwrap();
    let file_path = root.path().join("settings.json");
    write_file(
        &file_path,
        r#"{"env":{"EXAMPLE_PASSWORD":"hunter2-secret","TOKEN":"abc123"},"enabled":true,"list":[1,2]}"#,
    );
    let file = context_file(&file_path, "settings.json", ContextKind::Settings);
    let preview = preview(&file, 200_000).unwrap();
    assert!(preview.is_readable);
    assert!(!preview.truncated);
    assert!(!preview.text.contains("hunter2"));
    assert!(!preview.text.contains("abc123"));
    assert!(
        preview.text.contains("EXAMPLE_PASSWORD"),
        "keys remain visible"
    );
    assert!(preview.text.contains("env: object with 2 key(s)"));
    assert!(preview.text.contains("enabled: boolean"));
    assert!(preview.text.contains("list: list of 2"));
    assert!(preview.text.contains("[2 item(s)]"));
    assert!(preview.text.ends_with(
        "Values are hidden on purpose: settings and configuration files can contain credentials."
    ));
}

#[test]
fn invalid_json_settings_preview_never_shows_raw_content() {
    let root = tempdir().unwrap();
    let file_path = root.path().join("opencode.jsonc");
    write_file(
        &file_path,
        "{\n  // comment\n  \"api_key\": \"uc_super_secret_value\"\n}\n",
    );
    let file = context_file(&file_path, "opencode.jsonc", ContextKind::Configuration);
    let preview = preview(&file, 200_000).unwrap();
    assert!(preview.is_readable);
    assert!(!preview.text.contains("uc_super_secret_value"));
    assert_eq!(
        preview.text,
        "Not shown: this file is not strict JSON, so Berth cannot list its keys safely. Values are never displayed for settings or configuration files because they can contain credentials."
    );
}

#[test]
fn instruction_preview_shows_full_text() {
    let root = tempdir().unwrap();
    let file_path = root.path().join("CLAUDE.md");
    write_file(&file_path, "# Rules\nUse tabs.");
    let file = context_file(&file_path, "CLAUDE.md", ContextKind::Instructions);
    let preview = preview(&file, 200_000).unwrap();
    assert!(preview.is_readable);
    assert!(!preview.truncated);
    assert_eq!(preview.text, "# Rules\nUse tabs.");
}

#[test]
fn preview_trims_incomplete_utf8_at_truncation_boundary() {
    assert_eq!(trimming_incomplete_utf8(&"abç".as_bytes()[..3]), b"ab");
    assert_eq!(trimming_incomplete_utf8("abç".as_bytes()), "abç".as_bytes());
    assert_eq!(trimming_incomplete_utf8(b"ab"), b"ab");

    let root = tempdir().unwrap();
    let file_path = root.path().join("CLAUDE.md");
    write_file(&file_path, "abçdef");
    let file = context_file(&file_path, "CLAUDE.md", ContextKind::Instructions);

    let cut = preview(&file, 3).unwrap();
    assert!(cut.is_readable);
    assert!(cut.truncated);
    assert_eq!(cut.text, "ab");

    let complete = preview(&file, 4).unwrap();
    assert!(complete.truncated);
    assert_eq!(complete.text, "abç");

    let full = preview(&file, 64).unwrap();
    assert!(!full.truncated);
    assert_eq!(full.text, "abçdef");
}

#[test]
fn non_utf8_preview_is_reported_unreadable() {
    let root = tempdir().unwrap();
    let file_path = root.path().join("CLAUDE.md");
    fs::write(&file_path, [0xff, 0xfe, 0x00, 0x41]).unwrap();
    let file = context_file(&file_path, "CLAUDE.md", ContextKind::Instructions);
    let preview = preview(&file, 200_000).unwrap();
    assert!(!preview.is_readable);
    assert!(!preview.truncated);
    assert_eq!(preview.text, "");
}

#[test]
fn redacted_outline_describes_nested_values_without_leaking_them() {
    let outline = redacted_outline(
        r#"{"z":"secret-z","a":{"token":"secret-a-token","count":3,"items":["secret-1"]},"empty":null}"#,
    );
    assert!(!outline.contains("secret-z"));
    assert!(!outline.contains("secret-a-token"));
    assert!(!outline.contains("secret-1"));
    assert!(outline.contains("a: object with 3 key(s)"));
    assert!(outline.contains("  count: number"));
    assert!(outline.contains("  items: list of 1"));
    assert!(outline.contains("    [1 item(s)]"));
    assert!(outline.contains("  token: string (14 characters, hidden)"));
    assert!(outline.contains("empty: null"));
    // Keys are sorted.
    let z_index = outline.find("z:").unwrap();
    let a_index = outline.find("a:").unwrap();
    assert!(a_index < z_index);
    assert!(!outline.contains("\"secret"));
}

#[test]
fn copy_refuses_overwrite_without_confirmation() {
    let root = tempdir().unwrap();
    let project = root.path().join("app");
    write_file(&project.join("CLAUDE.md"), "# Claude rules");
    write_file(&project.join("AGENTS.md"), "# Agent rules");
    let environment = HostEnvironment::isolated(root.path().to_path_buf());
    let project_path = project.to_string_lossy().to_string();
    let files = discover(&environment, None, &[project_path]);
    let claude = files
        .iter()
        .find(|file| file.display_name == "CLAUDE.md")
        .unwrap();
    let target = project.join("AGENTS.md");

    let error = copy_instruction(claude, &target, false, None).unwrap_err();
    assert!(error.to_string().contains("already exists"));
    assert!(error.to_string().contains("backed up first"));
    assert_eq!(fs::read_to_string(&target).unwrap(), "# Agent rules");
}

#[test]
fn confirmed_overwrite_backs_up_existing_file_and_copies_atomically() {
    let root = tempdir().unwrap();
    let project = root.path().join("app");
    write_file(&project.join("CLAUDE.md"), "# Claude rules");
    write_file(&project.join("AGENTS.md"), "# Agent rules");
    let environment = HostEnvironment::isolated(root.path().to_path_buf());
    let project_path = project.to_string_lossy().to_string();
    let files = discover(&environment, None, &[project_path]);
    let claude = files
        .iter()
        .find(|file| file.display_name == "CLAUDE.md")
        .unwrap();
    let target = project.join("AGENTS.md");
    let now = Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap();

    let result = copy_instruction(claude, &target, true, Some(now)).unwrap();
    assert_eq!(fs::read_to_string(&target).unwrap(), "# Claude rules");
    let expected_backup = project.join("AGENTS.berth-backup-20260102-030405.md");
    assert_eq!(
        result.previous_version_backup.as_deref(),
        Some(expected_backup.to_string_lossy().as_ref())
    );
    assert_eq!(
        fs::read_to_string(&expected_backup).unwrap(),
        "# Agent rules"
    );
    assert_eq!(result.source, claude.path);
    assert_eq!(result.destination, target.to_string_lossy());

    // A second overwrite in the same second uses a fresh timestamp instead of clobbering
    // the previous backup.
    let second = copy_instruction(claude, &target, true, Some(now)).unwrap();
    let second_backup = second.previous_version_backup.unwrap();
    assert_ne!(second_backup, expected_backup.to_string_lossy().to_string());
    assert_eq!(
        fs::read_to_string(&second_backup).unwrap(),
        "# Claude rules"
    );
}

#[test]
fn copy_to_new_destination_has_no_backup_and_refuses_non_instructions() {
    let root = tempdir().unwrap();
    let source_path = root.path().join("CLAUDE.md");
    write_file(&source_path, "# Rules");
    let source = context_file(&source_path, "CLAUDE.md", ContextKind::Instructions);
    let destination = root.path().join("nested/AGENTS.md");
    fs::create_dir_all(destination.parent().unwrap()).unwrap();

    let result = copy_instruction(&source, &destination, false, None).unwrap();
    assert_eq!(result.previous_version_backup, None);
    assert_eq!(fs::read_to_string(&destination).unwrap(), "# Rules");

    let settings_path = root.path().join("settings.json");
    write_file(&settings_path, "{}");
    let settings = context_file(&settings_path, "settings.json", ContextKind::Settings);
    let error =
        copy_instruction(&settings, &root.path().join("copy.json"), true, None).unwrap_err();
    assert!(error.to_string().contains("inspect-only"));
    assert!(
        error
            .to_string()
            .contains("Only CLAUDE.md and AGENTS.md can be copied.")
    );
}

#[test]
fn copy_refuses_same_source_and_destination() {
    let root = tempdir().unwrap();
    let source_path = root.path().join("CLAUDE.md");
    write_file(&source_path, "# Rules");
    let source = context_file(&source_path, "CLAUDE.md", ContextKind::Instructions);
    let same = copy_instruction(&source, &source_path, true, None).unwrap_err();
    assert_eq!(
        same.to_string(),
        "Source and destination are the same file."
    );

    let equivalent = root.path().join(".").join("CLAUDE.md");
    let same_via_path = copy_instruction(&source, &equivalent, true, None).unwrap_err();
    assert_eq!(
        same_via_path.to_string(),
        "Source and destination are the same file."
    );
}

#[test]
fn discover_handles_claude_root_and_opencode_configuration_agents() {
    let root = tempdir().unwrap();
    let home = root.path().join("home");
    let claude_root = root.path().join("claude");
    write_file(
        &claude_root.join("AGENTS.md"),
        "# not a claude global file\n",
    );
    write_file(&claude_root.join("CLAUDE.md"), "# Claude\n");
    write_file(&claude_root.join("settings.json"), "{}\n");

    let left = root.path().join("repo-left");
    let right = root.path().join("repo-right");
    write_file(&left.join("CLAUDE.md"), "# Left\n");
    write_file(&right.join("CLAUDE.md"), "# Right\n");

    let environment = HostEnvironment::isolated(home);
    let files = discover(
        &environment,
        Some(&claude_root),
        &[
            right.to_string_lossy().to_string(),
            left.to_string_lossy().to_string(),
        ],
    );
    let project_paths: BTreeSet<String> = files
        .iter()
        .filter_map(|file| file.project_path.clone())
        .collect();
    assert_eq!(project_paths.len(), 2);
    let displays: BTreeSet<String> = files
        .iter()
        .filter(|file| file.project_path.is_none())
        .map(|file| file.display_name.clone())
        .collect();
    assert_eq!(
        displays,
        BTreeSet::from(["CLAUDE.md".to_string(), "settings.json".to_string()])
    );
}
