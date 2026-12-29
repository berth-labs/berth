use chrono::{TimeZone, Utc};
use serde_json::{Value, json};
use berth_core::db::AppDatabase;
use berth_core::environment::HostEnvironment;
use berth_core::harness::backup::HarnessBackup;
use berth_core::harness::{
    HarnessApp, HarnessEnvironment, McpMask, ensure_required_defaults, mask_json, mcp_catalog,
    mcp_import, mcp_set_enabled,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

fn make_env(home: &Path) -> HostEnvironment {
    HostEnvironment::new(home.to_path_buf(), BTreeMap::new())
}

fn write(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

fn insert_server(
    db: &AppDatabase,
    id: &str,
    name: &str,
    transport: &str,
    command: Option<&str>,
    url: Option<&str>,
    config_json: &str,
    enabled: &[HarnessApp],
) {
    let enabled_map: BTreeMap<String, bool> = enabled
        .iter()
        .map(|app| (app.raw().to_string(), true))
        .collect();
    let enabled_json = serde_json::to_string(&enabled_map).unwrap();
    db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO mcp_server (id, name, transport, command, url, configJSON, enabledJSON) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![id, name, transport, command, url, config_json, enabled_json],
        )?;
        Ok(())
    })
    .unwrap();
}

#[test]
fn harness_app_serialization_and_environment_detection() {
    let apps = HarnessApp::ALL;
    let raws: Vec<&str> = apps.iter().map(|app| app.raw()).collect();
    assert_eq!(
        raws,
        vec![
            "claude-code",
            "codex",
            "opencode",
            "zcode",
            "antigravity",
            "cursor"
        ]
    );
    let displays: Vec<&str> = apps.iter().map(|app| app.display_name()).collect();
    assert_eq!(
        displays,
        vec![
            "Claude Code",
            "Codex",
            "OpenCode",
            "ZCode",
            "Antigravity",
            "Cursor"
        ]
    );
    for app in apps {
        let encoded = serde_json::to_string(&app).unwrap();
        assert_eq!(encoded, format!("\"{}\"", app.raw()));
        let decoded: HarnessApp = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, app);
        assert_eq!(HarnessApp::from_raw(app.raw()), Some(app));
    }
    assert_eq!(HarnessApp::from_raw("nope"), None);

    let temp = TempDir::new().unwrap();
    let home = temp.path();
    let env = make_env(home);
    for app in apps {
        assert!(
            !HarnessEnvironment::is_installed(app, &env),
            "{app} should be absent"
        );
    }
    assert!(fs::read_dir(home).unwrap().next().is_none());

    for dir in [
        ".claude",
        ".codex",
        ".zcode",
        ".gemini/antigravity",
        ".cursor",
        ".config/opencode",
    ] {
        fs::create_dir_all(home.join(dir)).unwrap();
    }
    fs::write(home.join(".claude.json"), "{}").unwrap();
    for app in apps {
        assert!(
            HarnessEnvironment::is_installed(app, &env),
            "{app} should be present"
        );
    }
    assert_eq!(HarnessEnvironment::installed(&env), apps.to_vec());

    // XDG_CONFIG_HOME and data directory variants.
    let temp2 = TempDir::new().unwrap();
    let xdg = temp2.path().join("xdg");
    fs::create_dir_all(xdg.join("opencode")).unwrap();
    let xdg_env = HostEnvironment::new(
        temp2.path().to_path_buf(),
        BTreeMap::from([(
            "XDG_CONFIG_HOME".to_string(),
            xdg.to_string_lossy().to_string(),
        )]),
    );
    assert!(HarnessEnvironment::is_installed(
        HarnessApp::OpenCode,
        &xdg_env
    ));
    assert_eq!(
        HarnessEnvironment::installed(&xdg_env),
        vec![HarnessApp::OpenCode]
    );

    let temp3 = TempDir::new().unwrap();
    fs::create_dir_all(temp3.path().join(".local/share/opencode")).unwrap();
    assert!(HarnessEnvironment::is_installed(
        HarnessApp::OpenCode,
        &make_env(temp3.path())
    ));

    let temp4 = TempDir::new().unwrap();
    fs::create_dir_all(temp4.path().join(".gemini/config")).unwrap();
    assert!(HarnessEnvironment::is_installed(
        HarnessApp::Antigravity,
        &make_env(temp4.path())
    ));
}

#[test]
fn masking_hides_secrets_and_header_maps_recursively() {
    let masked = McpMask::mask(
        r#"{"command":"npx","env":{"API_KEY":"super-secret"},"headers":{"Authorization":"Bearer abc"},"http_headers":{"X-Token":"tok"},"args":[{"password":"secret-password-value"}]}"#,
    );
    assert!(!masked.contains("super-secret"));
    assert!(!masked.contains("Bearer abc"));
    assert!(!masked.contains("tok"));
    assert!(!masked.contains("secret-password-value"));
    assert!(masked.contains("••••"));
    assert!(masked.contains("npx"));
    assert_eq!(
        masked,
        mask_json(
            r#"{"command":"npx","env":{"API_KEY":"super-secret"},"headers":{"Authorization":"Bearer abc"},"http_headers":{"X-Token":"tok"},"args":[{"password":"secret-password-value"}]}"#
        )
    );
    assert_eq!(
        berth_core::harness::MCPMask::mask(r#"{"secret":"x"}"#),
        mask_json(r#"{"secret":"x"}"#)
    );
    // Invalid JSON is returned unchanged rather than failing.
    assert_eq!(mask_json("not json"), "not json");
}

#[test]
fn catalog_inserts_ultracontext_without_touching_harness_files() {
    let temp = TempDir::new().unwrap();
    let db = AppDatabase::open_in_memory().unwrap();
    let env = make_env(temp.path());
    let catalog = mcp_catalog(&db, &env).unwrap();
    assert_eq!(catalog.managed.len(), 1);
    let server = &catalog.managed[0];
    assert_eq!(server.name, "ultracontext");
    assert!(server.required);
    assert_eq!(server.transport, "http");
    assert_eq!(server.url.as_deref(), Some("http://127.0.0.1:18787/mcp"));
    assert_eq!(server.preview, "127.0.0.1");
    assert!(server.enabled.values().all(|v| *v));
    assert!(catalog.installed_harnesses.is_empty());
    assert!(fs::read_dir(temp.path()).unwrap().next().is_none());

    // Calling again is idempotent.
    let again = mcp_catalog(&db, &env).unwrap();
    assert_eq!(again.managed.len(), 1);
    assert_eq!(again.managed[0].id, server.id);
}

#[test]
fn discovers_real_shapes_across_harnesses_and_projects() {
    let temp = TempDir::new().unwrap();
    let home = temp.path();
    let db = AppDatabase::open_in_memory().unwrap();

    write(
        &home.join(".claude.json"),
        r#"{
          "keep": true,
          "mcpServers": {
            "claude-http": {"type":"http","url":"https://example.com/mcp","headers":{"Authorization":"Bearer SECRET-HEADER"}},
            "claude-stdio": {"type":"stdio","command":"npx","args":["-y","demo"],"env":{"API_KEY":"SECRET-ENV"}}
          }
        }"#,
    );
    write(
        &home.join(".codex/config.toml"),
        r#"model = "keep"
[mcp_servers."quoted-name"]
command = "gortex"
args = ["mcp"]
[mcp_servers.codex-http]
url = "https://codex.example/mcp"
[mcp_servers.codex-http.http_headers]
Authorization = "Bearer CODEX-SECRET"
[mcp_servers.dotted.name]
command = "ignored"
"#,
    );
    let xdg = temp.path().join("xdg");
    write(
        &xdg.join("opencode/opencode.jsonc"),
        r#"{
          // opencode jsonc with comments and trailing commas
          "$schema": "https://opencode.ai/config.json",
          "mcp": {
            "oc-local": {
              "type": "local",
              "command": ["demo", "serve"],
              "environment": {"OC_TOKEN": "SECRET-OC"},
              "enabled": true,
            },
            "oc-remote": {
              "type": "remote",
              "url": "https://remote.example/mcp",
              "headers": {"Authorization": "Bearer SECRET-OC-HEADER"},
            },
          },
        }"#,
    );
    write(
        &home.join(".zcode/cli/config.json"),
        r#"{
          "mcp": {
            "servers": {
              "zc-stdio": {"type":"stdio","command":"python3","args":["srv.py"],"env":{"K":"SECRET-Z"}},
              "zc-http": {"type":"http","url":"https://zc.example/mcp","headers":{"X":"1"},"timeoutMs":600000}
            }
          },
          "hooks": {"keep": true}
        }"#,
    );
    write(
        &home.join(".gemini/antigravity/mcp_config.json"),
        r#"{"mcpServers":{"ag-stdio":{"command":"gortex","args":["mcp"]},"ag-http":{"httpUrl":"https://ag.example/mcp","headers":{"Authorization":"Bearer SECRET-AG"}}}}"#,
    );
    write(
        &home.join(".gemini/config/mcp_config.json"),
        r#"{"mcpServers":{"ag-config":{"command":"other"}}}"#,
    );
    write(
        &home.join(".cursor/mcp.json"),
        r#"{"mcpServers":{"cur-remote":{"url":"https://cur.example/mcp","headers":{"Authorization":"Bearer SECRET-CUR"}}}}"#,
    );

    let project = temp.path().join("project");
    fs::create_dir_all(project.join(".cursor")).unwrap();
    write(
        &project.join(".mcp.json"),
        r#"{"mcpServers":{"proj-claude":{"command":"proj"}}}"#,
    );
    write(
        &project.join("opencode.json"),
        r#"{"mcp":{"proj-open":{"type":"local","command":["po"]}}}"#,
    );
    write(
        &project.join(".cursor/mcp.json"),
        r#"{"mcpServers":{"proj-cursor":{"url":"https://proj.example/mcp"}}}"#,
    );
    db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO project (id, agent, path, name, sessionCount, subagentCount, lastActivityAt, pathIsInferred) VALUES ('p1','claude-code',?1,'project',1,0,NULL,0)",
            rusqlite::params![project.to_string_lossy().to_string()],
        )?;
        Ok(())
    })
    .unwrap();

    let catalog_env = HostEnvironment::new(
        home.to_path_buf(),
        BTreeMap::from([(
            "XDG_CONFIG_HOME".to_string(),
            xdg.to_string_lossy().to_string(),
        )]),
    );
    let catalog = mcp_catalog(&db, &catalog_env).unwrap();
    let names: Vec<&str> = catalog.unmanaged.iter().map(|u| u.name.as_str()).collect();
    for expected in [
        "claude-http",
        "claude-stdio",
        "quoted-name",
        "codex-http",
        "dotted",
        "oc-local",
        "oc-remote",
        "zc-stdio",
        "zc-http",
        "ag-stdio",
        "ag-http",
        "ag-config",
        "cur-remote",
        "proj-claude",
        "proj-open",
        "proj-cursor",
    ] {
        assert!(names.contains(&expected), "missing {expected} in {names:?}");
    }
    assert!(
        !names.contains(&"http_headers"),
        "nested codex subtable must not be a server"
    );
    assert_eq!(names.len(), 16, "{names:?}");

    // Shape normalization and masking.
    let claude_http = catalog
        .unmanaged
        .iter()
        .find(|u| u.name == "claude-http")
        .unwrap();
    assert_eq!(claude_http.transport, "http");
    assert_eq!(claude_http.preview, "example.com");
    assert_eq!(claude_http.command, None);
    assert!(!claude_http.masked_config.contains("SECRET-HEADER"));
    assert!(claude_http.masked_config.contains("••••"));

    let claude_stdio = catalog
        .unmanaged
        .iter()
        .find(|u| u.name == "claude-stdio")
        .unwrap();
    assert_eq!(claude_stdio.transport, "stdio");
    assert_eq!(claude_stdio.command.as_deref(), Some("npx"));
    assert_eq!(claude_stdio.configured_command.as_deref(), Some("npx"));
    assert!(!claude_stdio.masked_config.contains("SECRET-ENV"));

    let codex_http = catalog
        .unmanaged
        .iter()
        .find(|u| u.name == "codex-http")
        .unwrap();
    assert_eq!(codex_http.transport, "http");
    assert_eq!(codex_http.harnesses, vec![HarnessApp::Codex]);
    assert_eq!(codex_http.url.as_deref(), Some("https://codex.example/mcp"));
    assert!(!codex_http.masked_config.contains("CODEX-SECRET"));

    let oc_local = catalog
        .unmanaged
        .iter()
        .find(|u| u.name == "oc-local")
        .unwrap();
    assert_eq!(oc_local.transport, "stdio");
    assert_eq!(oc_local.command.as_deref(), Some("demo"));
    assert!(!oc_local.masked_config.contains("SECRET-OC"));

    let oc_remote = catalog
        .unmanaged
        .iter()
        .find(|u| u.name == "oc-remote")
        .unwrap();
    assert_eq!(oc_remote.transport, "http");
    assert_eq!(oc_remote.url.as_deref(), Some("https://remote.example/mcp"));
    assert!(!oc_remote.masked_config.contains("SECRET-OC-HEADER"));

    let zc_http = catalog
        .unmanaged
        .iter()
        .find(|u| u.name == "zc-http")
        .unwrap();
    assert_eq!(zc_http.transport, "http");
    assert!(zc_http.masked_config.contains("timeoutMs"));
    assert!(zc_http.masked_config.contains("600000"));

    let ag_http = catalog
        .unmanaged
        .iter()
        .find(|u| u.name == "ag-http")
        .unwrap();
    assert_eq!(ag_http.transport, "http");
    assert_eq!(ag_http.url.as_deref(), Some("https://ag.example/mcp"));
    assert!(!ag_http.masked_config.contains("SECRET-AG"));

    let proj = catalog
        .unmanaged
        .iter()
        .find(|u| u.name == "proj-claude")
        .unwrap();
    assert_eq!(proj.scopes.len(), 1);
    assert_eq!(proj.scopes[0].harness, HarnessApp::ClaudeCode);
    assert_eq!(proj.scopes[0].scope, "project");
    assert_eq!(
        proj.scopes[0].project_path.as_deref(),
        Some(project.to_string_lossy().as_ref())
    );
    let proj_cursor = catalog
        .unmanaged
        .iter()
        .find(|u| u.name == "proj-cursor")
        .unwrap();
    assert_eq!(proj_cursor.harnesses, vec![HarnessApp::Cursor]);
    let proj_open = catalog
        .unmanaged
        .iter()
        .find(|u| u.name == "proj-open")
        .unwrap();
    assert_eq!(proj_open.harnesses, vec![HarnessApp::OpenCode]);

    // ZCode legacy fallback.
    let temp_legacy = TempDir::new().unwrap();
    write(
        &temp_legacy.path().join(".zcode/config.json"),
        r#"{"mcp":{"servers":{"legacy-z":{"type":"http","url":"https://legacy.example/mcp"}}}}"#,
    );
    let legacy_catalog = mcp_catalog(&db, &make_env(temp_legacy.path())).unwrap();
    assert!(
        legacy_catalog
            .unmanaged
            .iter()
            .any(|u| u.name == "legacy-z" && u.harnesses == vec![HarnessApp::Zcode])
    );
}

#[test]
fn import_preserves_raw_variants_canonical_config_and_is_idempotent() {
    let temp = TempDir::new().unwrap();
    let home = temp.path();
    let db = AppDatabase::open_in_memory().unwrap();

    write(
        &home.join(".claude.json"),
        r#"{"mcpServers":{"ultracontext":{"type":"http","url":"http://127.0.0.1:18787/mcp","headers":{"Authorization":"Bearer CLAUDE-SECRET","X-Custom":"yes"}}}}"#,
    );
    write(
        &home.join(".codex/config.toml"),
        r#"[mcp_servers.ultracontext]
url = "http://127.0.0.1:18787/mcp"
startup_timeout_sec = 30
[mcp_servers.ultracontext.http_headers]
Authorization = "Bearer CODEX-SECRET"
"#,
    );
    write(
        &home.join(".config/opencode/opencode.json"),
        r#"{"mcp":{"ultracontext":{"type":"remote","url":"http://127.0.0.1:18787/mcp","headers":{"Authorization":"Bearer OPENCODE-SECRET"}}}}"#,
    );
    write(
        &home.join(".zcode/cli/config.json"),
        r#"{"mcp":{"servers":{"ultracontext":{"type":"http","url":"http://127.0.0.1:18787/mcp","headers":{"Authorization":"Bearer ZCODE-SECRET"},"timeoutMs":600000}}}}"#,
    );
    write(
        &home.join(".gemini/antigravity/mcp_config.json"),
        r#"{"mcpServers":{"ultracontext":{"httpUrl":"http://127.0.0.1:18787/mcp","headers":{"Authorization":"Bearer ANTIGRAVITY-SECRET"}}}}"#,
    );
    write(
        &home.join(".cursor/mcp.json"),
        r#"{"mcpServers":{"ultracontext":{"url":"http://127.0.0.1:18787/mcp","headers":{"Authorization":"Bearer CURSOR-SECRET"}}}}"#,
    );

    let env = make_env(home);
    let result = mcp_import(&db, &env, None).unwrap();
    assert_eq!(result.imported, vec!["ultracontext"]);
    assert!(result.skipped.is_empty());
    assert!(result.failed.is_empty());

    let catalog = mcp_catalog(&db, &env).unwrap();
    let server = catalog
        .managed
        .iter()
        .find(|s| s.name == "ultracontext")
        .expect("imported server");
    assert_eq!(server.transport, "http");
    assert_eq!(server.url.as_deref(), Some("http://127.0.0.1:18787/mcp"));
    assert_eq!(server.preview, "127.0.0.1");
    assert_eq!(server.enabled.get("claude-code"), Some(&true));
    assert_eq!(server.enabled.get("codex"), Some(&true));
    assert_eq!(server.enabled.get("opencode"), Some(&true));
    assert_eq!(server.enabled.get("zcode"), Some(&true));
    assert_eq!(server.enabled.get("antigravity"), Some(&true));
    assert_eq!(server.enabled.get("cursor"), Some(&true));
    assert_eq!(server.variants.len(), 6);
    assert!(!server.masked_config.contains("SECRET"));
    for variant in &server.variants {
        assert!(!variant.masked_config.contains("SECRET"));
        assert!(variant.masked_config.contains("••••"));
    }
    assert!(
        server
            .variants
            .iter()
            .any(|v| v.harness == HarnessApp::Codex
                && v.masked_config.contains("startup_timeout_sec"))
    );
    assert!(
        server
            .variants
            .iter()
            .any(|v| v.harness == HarnessApp::Zcode && v.masked_config.contains("timeoutMs"))
    );

    // Verify DB canonical config and raw variants preserve fields.
    let (transport, config_json, enabled_json): (String, String, String) = db
        .with_conn(|conn| {
            Ok(conn.query_row(
                "SELECT transport, configJSON, enabledJSON FROM mcp_server WHERE name = 'ultracontext'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )?)
        })
        .unwrap();
    assert_eq!(transport, "http");
    let canonical: Value = serde_json::from_str(&config_json).unwrap();
    assert_eq!(canonical["type"], "http");
    assert_eq!(canonical["url"], "http://127.0.0.1:18787/mcp");
    assert!(canonical["headers"].is_object());
    assert_eq!(canonical["timeout"], 600000);
    assert_ne!(canonical, json!({}));
    let enabled: BTreeMap<String, bool> = serde_json::from_str(&enabled_json).unwrap();
    assert!(enabled.values().all(|v| *v));

    let (variant_count, codex_variant): (i64, String) = db
        .with_conn(|conn| {
            let count: i64 =
                conn.query_row("SELECT COUNT(*) FROM mcp_server_variant", [], |row| {
                    row.get(0)
                })?;
            let config: String = conn.query_row(
                "SELECT config_json FROM mcp_server_variant WHERE harness = 'codex'",
                [],
                |row| row.get(0),
            )?;
            Ok((count, config))
        })
        .unwrap();
    assert_eq!(variant_count, 6);
    let codex_raw: Value = serde_json::from_str(&codex_variant).unwrap();
    assert_eq!(codex_raw["url"], "http://127.0.0.1:18787/mcp");
    assert_eq!(codex_raw["startup_timeout_sec"], 30);
    assert_eq!(
        codex_raw["http_headers"]["Authorization"],
        "Bearer CODEX-SECRET"
    );

    // Re-import is idempotent.
    let second = mcp_import(&db, &env, None).unwrap();
    assert!(second.imported.is_empty());
    assert!(second.failed.is_empty());
    let third = mcp_import(
        &db,
        &env,
        Some(vec!["ultracontext".to_string(), "missing".to_string()]),
    )
    .unwrap();
    assert_eq!(third.skipped, vec!["ultracontext"]);
    assert_eq!(third.failed.len(), 1);
    assert_eq!(third.failed[0].name, "missing");

    // Project-scoped server import still keeps project variant info.
    let project = temp.path().join("p");
    fs::create_dir_all(&project).unwrap();
    write(
        &project.join(".mcp.json"),
        r#"{"mcpServers":{"project-demo":{"type":"stdio","command":"projdemo","args":["--flag"],"env":{"TOKEN":"P-SECRET"}}}}"#,
    );
    db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO project (id, agent, path, name, sessionCount, subagentCount, lastActivityAt, pathIsInferred) VALUES ('p2','claude-code',?1,'p',1,0,NULL,0)",
            rusqlite::params![project.to_string_lossy().to_string()],
        )?;
        Ok(())
    })
    .unwrap();
    let imported = mcp_import(&db, &env, Some(vec!["project-demo".to_string()])).unwrap();
    assert_eq!(imported.imported, vec!["project-demo"]);
    let catalog = mcp_catalog(&db, &env).unwrap();
    let managed = catalog
        .managed
        .iter()
        .find(|s| s.name == "project-demo")
        .unwrap();
    assert_eq!(managed.transport, "stdio");
    assert_eq!(managed.command.as_deref(), Some("projdemo"));
    assert_eq!(managed.enabled.get("claude-code"), Some(&true));
    assert_eq!(managed.variants.len(), 1);
    assert_eq!(managed.variants[0].scope, "project");
    assert_eq!(
        managed.variants[0].project_path.as_deref(),
        Some(project.to_string_lossy().as_ref())
    );
    assert!(!managed.masked_config.contains("P-SECRET"));
    let project_canonical: Value = serde_json::from_str(
        &db.with_conn(|conn| {
            Ok(conn.query_row(
                "SELECT configJSON FROM mcp_server WHERE name = 'project-demo'",
                [],
                |row| row.get::<_, String>(0),
            )?)
        })
        .unwrap(),
    )
    .unwrap();
    assert_eq!(project_canonical["type"], "stdio");
    assert_eq!(project_canonical["command"], "projdemo");
    assert_eq!(project_canonical["args"], json!(["--flag"]));
    assert_eq!(project_canonical["env"]["TOKEN"], "P-SECRET");
    assert_ne!(project_canonical, json!({}));
}

#[test]
fn toggle_writes_only_installed_harnesses_and_creates_expected_files() {
    // Claude installed, only Claude config is created; Codex/others are skipped.
    let temp = TempDir::new().unwrap();
    let home = temp.path();
    let db = AppDatabase::open_in_memory().unwrap();
    fs::create_dir_all(home.join(".claude")).unwrap();
    let env = make_env(home);
    let catalog = mcp_catalog(&db, &env).unwrap();
    let id = catalog.managed[0].id.clone();
    ensure_required_defaults(&db, &env).unwrap();
    let claude_text = fs::read_to_string(home.join(".claude.json")).unwrap();
    let claude: Value = serde_json::from_str(&claude_text).unwrap();
    assert_eq!(
        claude["mcpServers"]["ultracontext"]["url"],
        "http://127.0.0.1:18787/mcp"
    );
    for path in [".codex", ".config", ".zcode", ".gemini", ".cursor"] {
        assert!(!home.join(path).exists(), "{path} must not be created");
    }
    assert!(!home.join(".codex/config.toml").exists());
    let error = mcp_set_enabled(&db, &env, &id, HarnessApp::ClaudeCode, false).unwrap_err();
    assert!(error.to_string().contains("required"), "{error}");

    // OpenCode honors XDG config dir.
    let temp_xdg = TempDir::new().unwrap();
    let xdg = temp_xdg.path().join("xdg");
    fs::create_dir_all(xdg.join("opencode")).unwrap();
    let xdg_env = HostEnvironment::new(
        temp_xdg.path().to_path_buf(),
        BTreeMap::from([(
            "XDG_CONFIG_HOME".to_string(),
            xdg.to_string_lossy().to_string(),
        )]),
    );
    let db2 = AppDatabase::open_in_memory().unwrap();
    insert_server(
        &db2,
        "s1",
        "demo",
        "stdio",
        Some("demo"),
        None,
        r#"{"command":"demo"}"#,
        &[HarnessApp::OpenCode],
    );
    let cat2 = mcp_catalog(&db2, &xdg_env).unwrap();
    let demo_id = cat2
        .managed
        .iter()
        .find(|s| s.name == "demo")
        .unwrap()
        .id
        .clone();
    mcp_set_enabled(&db2, &xdg_env, &demo_id, HarnessApp::OpenCode, true).unwrap();
    assert!(xdg.join("opencode/opencode.json").is_file());
    assert!(!temp_xdg.path().join(".config/opencode").exists());
    let oc: Value =
        serde_json::from_str(&fs::read_to_string(xdg.join("opencode/opencode.json")).unwrap())
            .unwrap();
    assert_eq!(oc["mcp"]["demo"]["type"], "local");
    assert_eq!(oc["mcp"]["demo"]["command"], json!(["demo"]));
}

#[test]
fn projection_preserves_other_config_and_skips_unchanged_files() {
    let temp = TempDir::new().unwrap();
    let home = temp.path();
    let db = AppDatabase::open_in_memory().unwrap();
    fs::create_dir_all(home.join(".claude")).unwrap();
    let config = home.join(".claude.json");
    write(&config, r#"{"mcpServers":{},"keep":true}"#);

    insert_server(
        &db,
        "s1",
        "demo",
        "http",
        None,
        Some("https://example.com/mcp"),
        r#"{"type":"http","url":"https://example.com/mcp"}"#,
        &[],
    );
    let env = make_env(home);
    let catalog = mcp_catalog(&db, &env).unwrap();
    let demo_id = catalog
        .managed
        .iter()
        .find(|s| s.name == "demo")
        .unwrap()
        .id
        .clone();
    mcp_set_enabled(&db, &env, &demo_id, HarnessApp::ClaudeCode, true).unwrap();
    let first = fs::read_to_string(&config).unwrap();
    let first_json: Value = serde_json::from_str(&first).unwrap();
    assert_eq!(first_json["keep"], true);
    assert_eq!(
        first_json["mcpServers"]["demo"]["url"],
        "https://example.com/mcp"
    );
    let dot = config.metadata().unwrap().modified().unwrap();

    // Second projection with identical content must not rewrite or back up.
    std::thread::sleep(std::time::Duration::from_millis(20));
    mcp_set_enabled(&db, &env, &demo_id, HarnessApp::ClaudeCode, true).unwrap();
    assert_eq!(fs::read_to_string(&config).unwrap(), first);
    assert_eq!(config.metadata().unwrap().modified().unwrap(), dot);
    let backups: Vec<_> = fs::read_dir(home)
        .unwrap()
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with(".claude.json.berth-")
        })
        .collect();
    assert_eq!(
        backups.len(),
        1,
        "only the initial change should create a backup"
    );

    // Antigravity updates all existing config files and preserves shape.
    let temp_ag = TempDir::new().unwrap();
    let ag_home = temp_ag.path();
    fs::create_dir_all(ag_home.join(".gemini/antigravity")).unwrap();
    fs::create_dir_all(ag_home.join(".gemini/config")).unwrap();
    write(
        &ag_home.join(".gemini/antigravity/mcp_config.json"),
        r#"{"mcpServers":{"unmanaged-ag":{"command":"keep"}}}"#,
    );
    write(
        &ag_home.join(".gemini/config/mcp_config.json"),
        r#"{"mcpServers":{"unmanaged-ag":{"command":"keep"}}}"#,
    );
    let ag_db = AppDatabase::open_in_memory().unwrap();
    insert_server(
        &ag_db,
        "s-ag",
        "ag-demo",
        "http",
        None,
        Some("https://ag.example/mcp"),
        r#"{"type":"http","url":"https://ag.example/mcp","headers":{"Authorization":"Bearer X"}}"#,
        &[HarnessApp::Antigravity],
    );
    let ag_env = make_env(ag_home);
    let ag_catalog = mcp_catalog(&ag_db, &ag_env).unwrap();
    let ag_id = ag_catalog
        .managed
        .iter()
        .find(|s| s.name == "ag-demo")
        .unwrap()
        .id
        .clone();
    mcp_set_enabled(&ag_db, &ag_env, &ag_id, HarnessApp::Antigravity, true).unwrap();
    for path in [
        ag_home.join(".gemini/antigravity/mcp_config.json"),
        ag_home.join(".gemini/config/mcp_config.json"),
    ] {
        let value: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(value["mcpServers"]["unmanaged-ag"]["command"], "keep");
        assert_eq!(
            value["mcpServers"]["ag-demo"]["httpUrl"],
            "https://ag.example/mcp"
        );
        assert_eq!(
            value["mcpServers"]["ag-demo"]["headers"]["Authorization"],
            "Bearer X"
        );
    }
}

#[test]
fn backups_are_collision_safe_and_retention_is_bounded() {
    let temp = TempDir::new().unwrap();
    let config = temp.path().join("config.json");
    write(&config, "original");
    let fixed = Utc.timestamp_millis_opt(1_800_000_000_123).unwrap();
    let mut created: Vec<PathBuf> = Vec::new();
    for _ in 0..15 {
        let url = HarnessBackup::backup_at(&config, fixed, 10, false)
            .unwrap()
            .expect("backup path");
        created.push(url);
    }
    let unique: std::collections::HashSet<_> = created.iter().cloned().collect();
    assert_eq!(unique.len(), 15);
    let names: Vec<String> = fs::read_dir(temp.path())
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|name| name.starts_with("config.json.berth-") && name.ends_with(".bak"))
        .collect();
    assert_eq!(names.len(), 10);
    for (index, path) in created.iter().enumerate() {
        assert_eq!(path.is_file(), index >= 5, "backup {index} retention");
    }

    // Hidden directory backups use a leading dot and recurse.
    let skill_dir = temp.path().join("switch");
    fs::create_dir_all(&skill_dir).unwrap();
    write(&skill_dir.join("SKILL.md"), "body");
    let backup = HarnessBackup::backup_at(&skill_dir, fixed, 10, true)
        .unwrap()
        .unwrap();
    assert!(
        backup
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with(".switch.berth-")
    );
    assert_eq!(fs::read_to_string(backup.join("SKILL.md")).unwrap(), "body");
}

#[test]
fn projection_writes_codex_toml_quoting_subtables_and_rolls_back() {
    let temp = TempDir::new().unwrap();
    let home = temp.path();
    let db = AppDatabase::open_in_memory().unwrap();
    fs::create_dir_all(home.join(".codex")).unwrap();
    let codex_file = home.join(".codex/config.toml");
    write(
        &codex_file,
        r#"model = "keep"
[mcp_servers.legacy]
command = "old"
[other]
key = "value"
"#,
    );

    let weird_name = "odd \"name\"\\path\nline\ttab";
    let command = "echo \"quoted\" \\ path\nnext\tline\u{01}";
    let url_value = "https://example.com/a\"b\\c?x=1&y=\"2\"";
    insert_server(
        &db,
        "legacy",
        "legacy",
        "stdio",
        Some("old"),
        None,
        "{}",
        &[],
    );
    insert_server(
        &db,
        "weird",
        weird_name,
        "http",
        Some(command),
        Some(url_value),
        "{}",
        &[HarnessApp::Codex],
    );
    let env = make_env(home);
    let catalog = mcp_catalog(&db, &env).unwrap();
    let weird_id = catalog
        .managed
        .iter()
        .find(|s| s.name == weird_name)
        .unwrap()
        .id
        .clone();
    mcp_set_enabled(&db, &env, &weird_id, HarnessApp::Codex, true).unwrap();

    let text = fs::read_to_string(&codex_file).unwrap();
    assert!(text.contains("model = \"keep\""), "{text}");
    assert!(text.contains("[other]\nkey = \"value\""), "{text}");
    assert!(!text.contains("[mcp_servers.legacy]"), "{text}");
    assert!(
        text.contains(r#"command = "echo \"quoted\" \\ path\nnext\tline\u0001""#),
        "{text}"
    );
    assert!(
        text.contains(r#"url = "https://example.com/a\"b\\c?x=1&y=\"2\"""#),
        "{text}"
    );
    assert!(
        text.contains(r#"[mcp_servers."odd \"name\"\\path\nline\ttab"]"#),
        "{text}"
    );

    // Nested http_headers are fields of the server, not separate servers.
    let temp2 = TempDir::new().unwrap();
    let db2 = AppDatabase::open_in_memory().unwrap();
    fs::create_dir_all(temp2.path().join(".codex")).unwrap();
    write(
        &temp2.path().join(".codex/config.toml"),
        r#"[mcp_servers.codex-demo]
url = "https://codex.example/mcp"
[mcp_servers.codex-demo.http_headers]
Authorization = "Bearer SECRET"
"#,
    );
    let env2 = make_env(temp2.path());
    let catalog2 = mcp_catalog(&db2, &env2).unwrap();
    let names2: Vec<&str> = catalog2.unmanaged.iter().map(|u| u.name.as_str()).collect();
    assert_eq!(names2, vec!["codex-demo"]);
    let imported = mcp_import(&db2, &env2, None).unwrap();
    assert_eq!(imported.imported, vec!["codex-demo"]);
    let catalog3 = mcp_catalog(&db2, &env2).unwrap();
    let managed = catalog3
        .managed
        .iter()
        .find(|s| s.name == "codex-demo")
        .unwrap();
    assert!(!managed.masked_config.contains("SECRET"));
    // Toggle off removes the managed Codex table.
    let id = managed.id.clone();
    mcp_set_enabled(&db2, &env2, &id, HarnessApp::Codex, false).unwrap();
    let cleaned = fs::read_to_string(temp2.path().join(".codex/config.toml")).unwrap();
    assert!(!cleaned.contains("codex-demo"), "{cleaned}");
    assert!(!cleaned.contains("http_headers"), "{cleaned}");

    // Re-enabling preserves the nested http_headers sub-table shape.
    mcp_set_enabled(&db2, &env2, &id, HarnessApp::Codex, true).unwrap();
    let restored = fs::read_to_string(temp2.path().join(".codex/config.toml")).unwrap();
    assert!(
        restored.contains("[mcp_servers.codex-demo]"),
        "{restored}"
    );
    assert!(
        restored.contains("[mcp_servers.codex-demo.http_headers]"),
        "{restored}"
    );
    assert!(
        restored.contains("Authorization = \"Bearer SECRET\""),
        "{restored}"
    );

    // Rollback restores claude and codex when cursor config path is a directory.
    let temp3 = TempDir::new().unwrap();
    let home3 = temp3.path();
    let db3 = AppDatabase::open_in_memory().unwrap();
    fs::create_dir_all(home3.join(".claude")).unwrap();
    fs::create_dir_all(home3.join(".codex")).unwrap();
    fs::create_dir_all(home3.join(".cursor")).unwrap();
    write(
        &home3.join(".claude.json"),
        r#"{"mcpServers":{"existing":{"command":"keep"}},"other":true}"#,
    );
    write(&home3.join(".codex/config.toml"), "model = \"keep\"\n");
    fs::create_dir_all(home3.join(".cursor/mcp.json")).unwrap();
    insert_server(
        &db3,
        "rollback-demo",
        "rollback-demo",
        "http",
        None,
        Some("https://example.com/mcp"),
        r#"{"type":"http","url":"https://example.com/mcp"}"#,
        &[],
    );
    let env3 = make_env(home3);
    let catalog3 = mcp_catalog(&db3, &env3).unwrap();
    let context_id = catalog3
        .managed
        .iter()
        .find(|s| s.name == "rollback-demo")
        .unwrap()
        .id
        .clone();
    let error = mcp_set_enabled(&db3, &env3, &context_id, HarnessApp::ClaudeCode, true);
    assert!(error.is_err());
    assert_eq!(
        fs::read_to_string(home3.join(".claude.json")).unwrap(),
        r#"{"mcpServers":{"existing":{"command":"keep"}},"other":true}"#
    );
    assert_eq!(
        fs::read_to_string(home3.join(".codex/config.toml")).unwrap(),
        "model = \"keep\"\n"
    );

    // Rollback removes newly created config when later harness fails.
    let temp4 = TempDir::new().unwrap();
    let home4 = temp4.path();
    let db4 = AppDatabase::open_in_memory().unwrap();
    fs::create_dir_all(home4.join(".claude")).unwrap();
    fs::create_dir_all(home4.join(".cursor")).unwrap();
    fs::create_dir_all(home4.join(".cursor/mcp.json")).unwrap();
    insert_server(
        &db4,
        "rollback-demo",
        "rollback-demo",
        "http",
        None,
        Some("https://example.com/mcp"),
        r#"{"type":"http","url":"https://example.com/mcp"}"#,
        &[],
    );
    let env4 = make_env(home4);
    let catalog4 = mcp_catalog(&db4, &env4).unwrap();
    let context_id = catalog4
        .managed
        .iter()
        .find(|s| s.name == "rollback-demo")
        .unwrap()
        .id
        .clone();
    assert!(mcp_set_enabled(&db4, &env4, &context_id, HarnessApp::ClaudeCode, true).is_err());
    assert!(!home4.join(".claude.json").exists());
}

#[test]
fn required_ultracontext_defaults_project_auth_lock_and_adopt_existing_config() {
    let temp = TempDir::new().unwrap();
    let home = temp.path();
    let db = AppDatabase::open_in_memory().unwrap();
    fs::create_dir_all(home.join(".claude")).unwrap();
    fs::create_dir_all(home.join(".codex")).unwrap();
    write(
        &home.join(".berth/env"),
        "ULTRACONTEXT_BASE_URL=http://127.0.0.1:19999\nULTRACONTEXT_API_KEY=uc_test_key\n",
    );
    write(
        &home.join(".claude.json"),
        r#"{
          "mcpServers": {
            "ultracontext": {
              "type": "http",
              "url": "http://127.0.0.1:19999/mcp",
              "headers": {"Authorization": "Bearer OLD", "X-Custom": "yes"}
            },
            "unrelated": {"command": "keep"}
          },
          "keep": true
        }"#,
    );
    insert_server(
        &db,
        "demo-id",
        "demo",
        "http",
        None,
        Some("https://demo.example/mcp"),
        r#"{"type":"http","url":"https://demo.example/mcp"}"#,
        &[HarnessApp::ClaudeCode, HarnessApp::Codex],
    );
    let env = make_env(home);
    ensure_required_defaults(&db, &env).unwrap();

    let claude: Value =
        serde_json::from_str(&fs::read_to_string(home.join(".claude.json")).unwrap()).unwrap();
    assert_eq!(claude["keep"], true);
    assert_eq!(claude["mcpServers"]["unrelated"]["command"], "keep");
    assert_eq!(claude["mcpServers"]["ultracontext"]["url"], "http://127.0.0.1:19999/mcp");
    assert_eq!(claude["mcpServers"]["ultracontext"]["headers"]["X-Custom"], "yes");
    assert!(claude["mcpServers"].get("demo").is_none());

    let codex = fs::read_to_string(home.join(".codex/config.toml")).unwrap();
    assert!(codex.contains("[mcp_servers.ultracontext]"), "{codex}");
    assert!(codex.contains("url = \"http://127.0.0.1:19999/mcp\""), "{codex}");
    assert!(
        codex.contains("[mcp_servers.ultracontext.http_headers]"),
        "{codex}"
    );
    assert!(codex.contains("Authorization = \"Bearer uc_test_key\""), "{codex}");
    assert!(!codex.contains("demo"), "{codex}");

    let catalog = mcp_catalog(&db, &env).unwrap();
    let server = catalog
        .managed
        .iter()
        .find(|server| server.name == "ultracontext")
        .unwrap();
    assert!(server.required);
    assert_eq!(server.variants.len(), 1);
    assert_eq!(server.variants[0].harness, HarnessApp::ClaudeCode);
    assert!(!server.masked_config.contains("uc_test_key"));
    assert!(!server.masked_config.contains("Bearer OLD"));
    assert!(server.masked_config.contains("••••"));
    let error = mcp_set_enabled(&db, &env, &server.id, HarnessApp::ClaudeCode, false)
        .unwrap_err();
    assert!(error.to_string().contains("required"), "{error}");

    // Idempotent re-application does not rewrite unchanged files.
    let before = fs::metadata(home.join(".codex/config.toml")).unwrap().modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    ensure_required_defaults(&db, &env).unwrap();
    let after = fs::metadata(home.join(".codex/config.toml")).unwrap().modified().unwrap();
    assert_eq!(before, after);
}
