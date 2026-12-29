use chrono::{TimeZone, Utc};
use flate2::write::GzEncoder;
use flate2::Compression;
use std::io::Write as IoWrite;
use berth_core::agents::{AgentRegistry, CoreError, CoreResult};
use berth_core::remote::{
    DaemonProcess, IndexHTTPClient, IndexHealth, IndexPaths, IndexProcessRunner, IndexRuntime,
    IndexSecrets, IndexStatus, LiveIndexProcessRunner, ProcessResult, SessionIngest, redact, ULTRACONTEXT_CLI_VERSION, ULTRACONTEXT_STACK_URL,
};
use berth_core::{
    AgentKind, ContentPart, FileReference, HostEnvironment, Message, MessageRole, SessionSummary,
    ToolCall, ToolResult,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU16, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tempfile::tempdir;

fn write_file(path: &Path, contents: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, contents).unwrap();
}

fn write_executable(path: &Path) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, "#!/bin/sh\nexit 0\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = fs::metadata(path).unwrap().permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(path, permissions).unwrap();
    }
}

#[derive(Clone, Debug)]
struct RecordedCall {
    executable: PathBuf,
    arguments: Vec<String>,
    environment: Option<BTreeMap<String, String>>,
    cwd: Option<PathBuf>,
}

#[derive(Clone, Debug)]
struct RecordedSpawn {
    executable: PathBuf,
    arguments: Vec<String>,
    environment: BTreeMap<String, String>,
    log_path: PathBuf,
}

struct FakeDaemonState {
    pid: u32,
    running: AtomicBool,
    terminate_count: AtomicUsize,
}

struct FakeDaemon {
    state: Arc<FakeDaemonState>,
}

impl DaemonProcess for FakeDaemon {
    fn pid(&self) -> u32 {
        self.state.pid
    }

    fn is_running(&mut self) -> bool {
        self.state.running.load(Ordering::SeqCst)
    }

    fn terminate(&mut self) {
        self.state.terminate_count.fetch_add(1, Ordering::SeqCst);
        self.state.running.store(false, Ordering::SeqCst);
    }
}

struct FakeRunnerState {
    calls: Mutex<Vec<RecordedCall>>,
    spawns: Mutex<Vec<RecordedSpawn>>,
    daemons: Mutex<Vec<Arc<FakeDaemonState>>>,
    docker_info_exit: AtomicI32,
    kiri_start_exit: AtomicI32,
    compose_up_exit: AtomicI32,
    next_pid: AtomicUsize,
}

#[derive(Clone)]
struct FakeRunner {
    state: Arc<FakeRunnerState>,
}

impl FakeRunner {
    fn new() -> Self {
        Self {
            state: Arc::new(FakeRunnerState {
                calls: Mutex::new(Vec::new()),
                spawns: Mutex::new(Vec::new()),
                daemons: Mutex::new(Vec::new()),
                docker_info_exit: AtomicI32::new(0),
                kiri_start_exit: AtomicI32::new(0),
                compose_up_exit: AtomicI32::new(0),
                next_pid: AtomicUsize::new(4200),
            }),
        }
    }

    fn calls(&self) -> Vec<RecordedCall> {
        self.state.calls.lock().unwrap().clone()
    }

    fn spawns(&self) -> Vec<RecordedSpawn> {
        self.state.spawns.lock().unwrap().clone()
    }

    fn daemons(&self) -> Vec<Arc<FakeDaemonState>> {
        self.state.daemons.lock().unwrap().clone()
    }

    fn terminate_count(&self) -> usize {
        self.daemons()
            .iter()
            .map(|daemon| daemon.terminate_count.load(Ordering::SeqCst))
            .sum()
    }

    fn set_docker_info_exit(&self, code: i32) {
        self.state.docker_info_exit.store(code, Ordering::SeqCst);
    }

    fn set_kiri_start_exit(&self, code: i32) {
        self.state.kiri_start_exit.store(code, Ordering::SeqCst);
    }
}

impl IndexProcessRunner for FakeRunner {
    fn run(
        &self,
        executable: &Path,
        arguments: &[String],
        environment: Option<&BTreeMap<String, String>>,
        cwd: Option<&Path>,
    ) -> CoreResult<ProcessResult> {
        self.state.calls.lock().unwrap().push(RecordedCall {
            executable: executable.to_path_buf(),
            arguments: arguments.to_vec(),
            environment: environment.cloned(),
            cwd: cwd.map(Path::to_path_buf),
        });
        let file_name = executable
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default();
        if file_name == "npm" {
            if let Some(position) = arguments.iter().position(|argument| argument == "--prefix") {
                if let Some(prefix) = arguments.get(position + 1) {
                    let entry = Path::new(prefix)
                        .join("node_modules/ultracontext/dist/cli/sdk-sync.mjs");
                    if let Some(parent) = entry.parent() {
                        fs::create_dir_all(parent).unwrap();
                    }
                    fs::write(entry, "// fake cli").unwrap();
                }
            }
        }
        let exit_code = if file_name == "docker" && arguments == ["info"] {
            self.state.docker_info_exit.load(Ordering::SeqCst)
        } else if file_name == "kiri" && arguments == ["engine".to_string(), "start".to_string()] {
            self.state.kiri_start_exit.load(Ordering::SeqCst)
        } else if arguments.iter().any(|argument| argument == "up") {
            self.state.compose_up_exit.load(Ordering::SeqCst)
        } else {
            0
        };
        Ok(ProcessResult {
            exit_code,
            stdout: String::new(),
            stderr: String::new(),
            timed_out: false,
            truncated: false,
            duration: Duration::ZERO,
        })
    }

    fn spawn_daemon(
        &self,
        executable: &Path,
        arguments: &[String],
        environment: &BTreeMap<String, String>,
        log_path: &Path,
    ) -> CoreResult<Box<dyn DaemonProcess>> {
        self.state.spawns.lock().unwrap().push(RecordedSpawn {
            executable: executable.to_path_buf(),
            arguments: arguments.to_vec(),
            environment: environment.clone(),
            log_path: log_path.to_path_buf(),
        });
        let pid = self.state.next_pid.fetch_add(1, Ordering::SeqCst) as u32;
        let daemon = Arc::new(FakeDaemonState {
            pid,
            running: AtomicBool::new(true),
            terminate_count: AtomicUsize::new(0),
        });
        self.state.daemons.lock().unwrap().push(Arc::clone(&daemon));
        Ok(Box::new(FakeDaemon { state: daemon }))
    }
}

#[derive(Clone, Debug)]
struct RecordedRequest {
    method: &'static str,
    url: String,
    api_key: String,
    body: Vec<u8>,
}

struct FakeHTTPState {
    requests: Mutex<Vec<RecordedRequest>>,
    get_status: AtomicU16,
    context_status: AtomicU16,
    batch_status: AtomicU16,
    context_counter: AtomicUsize,
}

#[derive(Clone)]
struct FakeHTTP {
    state: Arc<FakeHTTPState>,
}

impl FakeHTTP {
    fn new() -> Self {
        Self {
            state: Arc::new(FakeHTTPState {
                requests: Mutex::new(Vec::new()),
                get_status: AtomicU16::new(200),
                context_status: AtomicU16::new(200),
                batch_status: AtomicU16::new(200),
                context_counter: AtomicUsize::new(0),
            }),
        }
    }

    fn requests(&self) -> Vec<RecordedRequest> {
        self.state.requests.lock().unwrap().clone()
    }

    fn set_context_status(&self, status: u16) {
        self.state.context_status.store(status, Ordering::SeqCst);
    }

    fn set_batch_status(&self, status: u16) {
        self.state.batch_status.store(status, Ordering::SeqCst);
    }
}

impl IndexHTTPClient for FakeHTTP {
    fn get(&self, url: &str, api_key: &str) -> CoreResult<(u16, Vec<u8>)> {
        self.state.requests.lock().unwrap().push(RecordedRequest {
            method: "GET",
            url: url.to_string(),
            api_key: api_key.to_string(),
            body: Vec::new(),
        });
        if url.contains("github.com") {
            return Ok((200, stack_archive()));
        }
        let status = self.state.get_status.load(Ordering::SeqCst);
        if status == 0 {
            return Err(CoreError::msg("network unavailable"));
        }
        Ok((status, b"{}".to_vec()))
    }

    fn post(&self, url: &str, api_key: &str, body: &[u8]) -> CoreResult<(u16, Vec<u8>)> {
        self.state.requests.lock().unwrap().push(RecordedRequest {
            method: "POST",
            url: url.to_string(),
            api_key: api_key.to_string(),
            body: body.to_vec(),
        });
        if url.ends_with("/v1/keys") {
            return Ok((200, br#"{"key":"uc_live_generated"}"#.to_vec()));
        }
        if url.ends_with("/contexts") {
            let status = self.state.context_status.load(Ordering::SeqCst);
            if (200..300).contains(&status) {
                let id = self.state.context_counter.fetch_add(1, Ordering::SeqCst) + 1;
                let body = format!("{{\"id\":\"ctx-{id}\"}}").into_bytes();
                return Ok((status, body));
            }
            return Ok((status, b"{}".to_vec()));
        }
        let status = self.state.batch_status.load(Ordering::SeqCst);
        Ok((status, b"{}".to_vec()))
    }
}


fn append_archive_file(builder: &mut tar::Builder<GzEncoder<Vec<u8>>>, path: &str, content: &str) {
    let data = content.as_bytes();
    let mut header = tar::Header::new_gnu();
    header.set_size(data.len() as u64);
    header.set_mode(0o644);
    header.set_cksum();
    builder.append_data(&mut header, path, data).unwrap();
}

fn stack_archive() -> Vec<u8> {
    let encoder = GzEncoder::new(Vec::new(), Compression::default());
    let mut builder = tar::Builder::new(encoder);
    let root = "ultracontext-fb93eb8d966f0b4119698b37ea524ff9144c4caf";
    append_archive_file(
        &mut builder,
        &format!("{root}/package.json"),
        r#"{"name":"ultracontext-monorepo","private":true}"#,
    );
    append_archive_file(
        &mut builder,
        &format!("{root}/pnpm-workspace.yaml"),
        "packages:\n  - \"apps/*\"\n",
    );
    append_archive_file(
        &mut builder,
        &format!("{root}/apps/api/package.json"),
        r#"{"name":"ultracontext-api"}"#,
    );
    append_archive_file(
        &mut builder,
        &format!("{root}/apps/postgres/init.sql"),
        "CREATE TABLE IF NOT EXISTS projects (id BIGSERIAL PRIMARY KEY);\n",
    );
    let encoder = builder.into_inner().unwrap();
    encoder.finish().unwrap()
}

fn runtime_fixture() -> (
    tempfile::TempDir,
    HostEnvironment,
    IndexPaths,
    Arc<FakeRunner>,
    Arc<FakeHTTP>,
) {
    let root = tempdir().unwrap();
    let home = root.path().join("home");
    fs::create_dir_all(&home).unwrap();
    let bin = root.path().join("bin");
    write_executable(&bin.join("docker"));
    write_executable(&bin.join("docker-compose"));

    let mut variables = BTreeMap::new();
    variables.insert("PATH".to_string(), bin.to_string_lossy().to_string());
    let environment = HostEnvironment::new(home.clone(), variables);
    let paths = IndexPaths::standard(&environment);

    let source = home.join(".agents/ultracontext");
    write_file(
        &source.join("docker-compose.yml"),
        "services:\n  db:\n    volumes:\n      - ${HOME}/.agents/ultracontext/db:/var/lib/postgresql/data\n      - ${HOME}/.agents/ultracontext/schema/init.sql:/docker-entrypoint-initdb.d/init.sql\n",
    );
    write_file(&source.join("schema/init.sql"), "CREATE TABLE contexts();");
    write_file(&source.join("config/.env"), "# local config\n");

    let old = home.join(".ultracontext");
    write_file(
        &old.join("env"),
        "CONTEXT_INDEX_BASE_URL=http://127.0.0.1:19999\nCONTEXT_INDEX_API_KEY=uc_secret_test\nADMIN_API_KEY=admin_secret\nCONTEXT_INDEX_DAEMON=/fake/context-index\n",
    );

    (
        root,
        environment,
        paths,
        Arc::new(FakeRunner::new()),
        Arc::new(FakeHTTP::new()),
    )
}

fn make_runtime(
    environment: HostEnvironment,
    paths: IndexPaths,
    runner: Arc<FakeRunner>,
    http: Arc<FakeHTTP>,
) -> IndexRuntime {
    IndexRuntime::with_dependencies(environment, Some(paths), runner, http)
        .with_health_polling(2, Duration::from_millis(1))
}

#[test]
fn paths_and_secrets_match_reference_layout() {
    let home = PathBuf::from("/tmp/berth-example-home");
    let paths = IndexPaths::new(home.join(".berth"));
    assert_eq!(paths.index_root(), paths.home.join("index"));
    assert_eq!(paths.database_directory(), paths.home.join("index/db"));
    assert_eq!(paths.config_directory(), paths.home.join("index/config"));
    assert_eq!(paths.config_env(), paths.home.join("index/config/.env"));
    assert_eq!(paths.client_env(), paths.home.join("env"));
    assert_eq!(paths.env(), paths.home.join("env"));
    assert_eq!(paths.logs(), paths.home.join("logs"));
    assert_eq!(paths.skills(), paths.home.join("skills"));
    assert_eq!(
        paths.compose_file(),
        paths.home.join("index/docker-compose.yml")
    );
    assert_eq!(paths.ingest_state(), paths.home.join("ingest-state.json"));
    assert_eq!(paths.ingest_log(), paths.home.join("logs/ingest.log"));
    assert_eq!(paths.daemon_log(), paths.home.join("logs/daemon.log"));
    assert_eq!(paths.runtime_log(), paths.home.join("logs/runtime.log"));

    let environment = HostEnvironment::new(home.clone(), BTreeMap::new());
    assert_eq!(
        IndexPaths::standard(&environment).home,
        home.join(".berth")
    );
}

#[test]
fn secrets_parse_env_and_prefer_config_values() {
    let root = tempdir().unwrap();
    let home = root.path().join("home");
    fs::create_dir_all(&home).unwrap();
    let paths = IndexPaths::standard(&HostEnvironment::new(home, BTreeMap::new()));
    write_file(
        &paths.client_env(),
        "# comment\n\nCONTEXT_INDEX_BASE_URL=http://127.0.0.1:18888\nADMIN_API_KEY=admin-key\nSOME_API_KEY=uc_client\nCONTEXT_INDEX_DAEMON=/opt/context-index\n",
    );
    write_file(
        &paths.config_env(),
        "OTHER_BASE_URL=http://127.0.0.1:19999\nCLAUDE_API_KEY=uc_config\n",
    );
    let secrets = IndexSecrets::load(&paths).unwrap();
    assert_eq!(secrets.base_url, "http://127.0.0.1:19999");
    assert_eq!(secrets.api_key, "uc_config");
    assert_eq!(secrets.daemon_path.as_deref(), Some("/opt/context-index"));

    let parsed = IndexSecrets::parse_env(&paths.client_env()).unwrap();
    assert_eq!(parsed.len(), 4);
    assert_eq!(parsed[0].0, "CONTEXT_INDEX_BASE_URL");

    write_file(&paths.client_env(), "ADMIN_API_KEY=admin-only\n");
    fs::remove_file(paths.config_env()).unwrap();
    let admin_only = IndexSecrets::load(&paths).unwrap();
    assert_eq!(admin_only.base_url, "http://127.0.0.1:18787");
    assert_eq!(admin_only.api_key, "");

    write_file(&paths.client_env(), "CONTEXT_INDEX_BASE_URL=http://[bad\n");
    let error = IndexSecrets::load(&paths).unwrap_err();
    assert_eq!(error.to_string(), "UltraContext URL is invalid.");
}

#[test]
fn isolated_home_skips_runtime_entirely() {
    let root = tempdir().unwrap();
    let home = root.path().join("isolated");
    fs::create_dir_all(&home).unwrap();
    let mut variables = BTreeMap::new();
    variables.insert(
        "BERTH_HOME".to_string(),
        home.to_string_lossy().to_string(),
    );
    let environment = HostEnvironment::new(home, variables);
    let paths = IndexPaths::standard(&environment);
    let runner = Arc::new(FakeRunner::new());
    let http = Arc::new(FakeHTTP::new());
    let mut runtime = make_runtime(environment, paths, runner.clone(), http.clone());
    let health = runtime.ensure_ready().unwrap();
    assert_eq!(health.status, IndexStatus::Healthy);
    assert_eq!(health.step, "isolated");
    assert_eq!(
        health.detail,
        "Isolated home skips UltraContext."
    );
    assert!(runner.calls().is_empty());
    assert!(runner.spawns().is_empty());
    assert!(http.requests().is_empty());
}

#[test]
fn ensure_ready_migrates_runtime_starts_daemon_once_and_stops_it() {
    let (_root, environment, paths, runner, http) = runtime_fixture();
    let mut runtime = make_runtime(environment, paths.clone(), runner.clone(), http.clone());
    let health = runtime.ensure_ready().unwrap();
    assert_eq!(health.status, IndexStatus::Healthy);
    assert_eq!(health.step, "ready");
    assert_eq!(health.detail, "UltraContext is healthy.");
    assert_eq!(health.api_host, "127.0.0.1:18787");
    assert!(health.last_ingest_at.is_none());
    assert!(health.session_counts.is_empty());
    assert!(
        health
            .log_excerpt
            .contains("Migrated UltraContext files into")
    );
    assert!(!health.log_excerpt.contains("uc_secret_test"));
    assert!(!health.log_excerpt.contains("admin_secret"));

    // Compose files were copied and volume paths rewritten.
    assert!(paths.compose_file().exists());
    let compose = fs::read_to_string(paths.compose_file()).unwrap();
    assert!(!compose.contains("${HOME}/.agents/ultracontext/db"));
    assert!(!compose.contains("${HOME}/.agents/ultracontext/schema/init.sql"));
    assert!(compose.contains(&paths.database_directory().to_string_lossy().to_string()));
    assert!(
        compose.contains(
            &paths
                .index_root()
                .join("schema/init.sql")
                .to_string_lossy()
                .to_string()
        )
    );
    assert!(paths.index_root().join("schema/init.sql").exists());
    assert!(paths.config_env().exists());
    assert!(paths.index_root().join(".env").exists());
    #[cfg(unix)]
    assert_eq!(
        fs::read_link(paths.index_root().join(".env")).unwrap(),
        paths.config_env()
    );

    // Old client env was migrated.
    assert!(paths.client_env().exists());
    assert!(
        fs::read_to_string(paths.client_env())
            .unwrap()
            .contains("CONTEXT_INDEX_API_KEY=uc_secret_test")
    );
    assert!(_root.path().join("home/.ultracontext/env").exists());

    let calls = runner.calls();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].executable, _root.path().join("bin/docker"));
    assert_eq!(calls[0].arguments, vec!["info".to_string()]);
    assert!(calls[0].environment.is_some());
    assert_eq!(calls[1].executable, _root.path().join("bin/docker-compose"));
    assert!(calls[1].arguments.starts_with(&[
        "--project-directory".to_string(),
        paths.index_root().to_string_lossy().to_string(),
        "-f".to_string(),
        paths.compose_file().to_string_lossy().to_string(),
    ]));
    assert!(
        calls[1]
            .arguments
            .ends_with(&["up".to_string(), "-d".to_string()])
    );
    assert_eq!(calls[1].cwd.as_deref(), Some(paths.index_root().as_path()));

    let spawns = runner.spawns();
    assert_eq!(spawns.len(), 1);
    assert_eq!(spawns[0].executable, PathBuf::from("/fake/context-index"));
    assert_eq!(spawns[0].arguments, vec!["daemon".to_string()]);
    assert_eq!(spawns[0].log_path, paths.daemon_log());
    assert_eq!(
        spawns[0]
            .environment
            .get("CONTEXT_INDEX_API_KEY")
            .map(String::as_str),
        Some("uc_secret_test")
    );
    assert_eq!(runtime.daemon_pid(), Some(4200));

    let requests = http.requests();
    assert!(!requests.is_empty());
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].url, "http://127.0.0.1:19999/health");
    assert_eq!(requests[0].api_key, "uc_secret_test");

    // Repeated ensure_ready must not spawn a duplicate daemon.
    let second = runtime.ensure_ready().unwrap();
    assert_eq!(second.status, IndexStatus::Healthy);
    assert_eq!(runner.spawns().len(), 1);
    assert_eq!(runtime.daemon_pid(), Some(4200));
    assert_eq!(runner.terminate_count(), 0);

    // Stop terminates the tracked daemon and brings compose down.
    let stopped = runtime.stop().unwrap();
    assert_eq!(stopped.status, IndexStatus::Stopped);
    assert_eq!(stopped.step, "stop");
    assert_eq!(stopped.detail, "UltraContext stopped.");
    assert_eq!(runtime.daemon_pid(), None);
    assert_eq!(runner.terminate_count(), 1);
    let calls = runner.calls();
    let last = calls.last().unwrap();
    assert!(last.arguments.ends_with(&["down".to_string()]));

    // Starting again spawns a fresh daemon.
    let restarted = runtime.start().unwrap();
    assert_eq!(restarted.status, IndexStatus::Healthy);
    assert_eq!(runner.spawns().len(), 2);
    assert_eq!(runtime.daemon_pid(), Some(4201));

    // Restart also stops and starts cleanly.
    let restarted = runtime.restart().unwrap();
    assert_eq!(restarted.status, IndexStatus::Healthy);
    assert_eq!(runner.terminate_count(), 2);
    assert_eq!(runner.spawns().len(), 3);
    assert_eq!(runtime.daemon_pid(), Some(4202));
}

#[test]
fn daemon_that_exited_is_replaced_on_next_ensure_ready() {
    let (_root, environment, paths, runner, http) = runtime_fixture();
    let mut runtime = make_runtime(environment, paths, runner.clone(), http);
    runtime.ensure_ready().unwrap();
    assert_eq!(runner.spawns().len(), 1);
    let daemon = runner.daemons()[0].clone();
    daemon.running.store(false, Ordering::SeqCst);

    let health = runtime.ensure_ready().unwrap();
    assert_eq!(health.status, IndexStatus::Healthy);
    assert_eq!(runner.spawns().len(), 2);
    assert_eq!(runtime.daemon_pid(), Some(4201));
    assert_eq!(runner.terminate_count(), 0);
}

#[test]
fn fresh_install_requires_node_and_npm() {
    let root = tempdir().unwrap();
    let home = root.path().join("home");
    fs::create_dir_all(&home).unwrap();
    let environment = HostEnvironment::new(home, BTreeMap::new());
    let paths = IndexPaths::standard(&environment);
    let runner = Arc::new(FakeRunner::new());
    let http = Arc::new(FakeHTTP::new());
    let mut runtime = make_runtime(environment, paths.clone(), runner.clone(), http.clone());
    let error = runtime.ensure_ready().unwrap_err();
    assert!(error.to_string().contains("Node.js 22"), "{error}");
    let health = runtime.health();
    assert_eq!(health.status, IndexStatus::Failed);
    assert_eq!(health.step, "cli");
    assert!(runner.calls().is_empty());
    assert!(runner.spawns().is_empty());
    assert!(!http.requests().is_empty());
}

#[test]
fn stop_without_install_is_stopped_and_terminates_no_daemon() {
    let root = tempdir().unwrap();
    let home = root.path().join("home");
    fs::create_dir_all(&home).unwrap();
    let environment = HostEnvironment::new(home, BTreeMap::new());
    let paths = IndexPaths::standard(&environment);
    let runner = Arc::new(FakeRunner::new());
    let http = Arc::new(FakeHTTP::new());
    let mut runtime = make_runtime(environment, paths, runner.clone(), http);
    let stopped = runtime.stop().unwrap();
    assert_eq!(stopped.status, IndexStatus::Stopped);
    assert_eq!(stopped.step, "stop");
    assert_eq!(stopped.detail, "UltraContext is not installed.");
    assert!(runner.calls().is_empty());
}

#[test]
fn engine_falls_back_to_kiri_when_docker_info_fails() {
    let (_root, environment, paths, runner, http) = runtime_fixture();
    let home = environment.home_directory.clone();
    let kiri = home.join(".kiri/bin/kiri");
    write_executable(&kiri);
    runner.set_docker_info_exit(1);
    runner.set_kiri_start_exit(0);
    let mut runtime = make_runtime(environment, paths, runner.clone(), http);
    let health = runtime.ensure_ready().unwrap();
    assert_eq!(health.status, IndexStatus::Healthy);
    let calls = runner.calls();
    assert!(calls.iter().any(|call| {
        call.executable == kiri && call.arguments == vec!["engine".to_string(), "start".to_string()]
    }));
}

#[test]
fn engine_fallback_failure_is_reported() {
    let (_root, environment, paths, runner, http) = runtime_fixture();
    let kiri = environment.home_directory.join(".kiri/bin/kiri");
    write_executable(&kiri);
    runner.set_docker_info_exit(1);
    runner.set_kiri_start_exit(1);
    let mut runtime = make_runtime(environment, paths, runner, http);
    let error = runtime.ensure_ready().unwrap_err();
    assert_eq!(
        error.to_string(),
        "The container engine could not be started."
    );
    assert_eq!(runtime.health().status, IndexStatus::Failed);
    assert_eq!(runtime.health().step, "engine");
}

#[test]
fn recent_logs_are_redacted_and_tailed_to_forty_lines() {
    let root = tempdir().unwrap();
    let home = root.path().join("home");
    fs::create_dir_all(&home).unwrap();
    let environment = HostEnvironment::new(home, BTreeMap::new());
    let paths = IndexPaths::standard(&environment);
    let runner = Arc::new(FakeRunner::new());
    let http = Arc::new(FakeHTTP::new());
    let runtime = make_runtime(environment, paths.clone(), runner, http);

    let mut runtime_log = String::new();
    for index in 0..50 {
        runtime_log.push_str(&format!("line {index}\n"));
    }
    write_file(&paths.runtime_log(), &runtime_log);
    write_file(
        &paths.ingest_log(),
        "API_KEY=uc_super_secret\npassword: hunter2\ntoken = tok_abc\n",
    );
    write_file(
        &paths.daemon_log(),
        "secret: topsecret\nBearer bearer_secret\n\"api_key\": \"json_secret\"\n",
    );

    let logs = runtime.recent_logs();
    for secret in [
        "uc_super_secret",
        "hunter2",
        "tok_abc",
        "topsecret",
        "bearer_secret",
        "json_secret",
    ] {
        assert!(!logs.contains(secret), "log leaked {secret}: {logs}");
    }
    assert!(logs.contains("API_KEY=••••"));
    assert!(logs.contains("password=••••"));
    assert!(logs.contains("token=••••"));
    assert!(logs.contains("secret=••••"));
    assert!(logs.contains("Bearer ••••"));
    assert!(logs.contains("\"api_key\": \"••••\""));
    let lines: Vec<&str> = logs.split('\n').collect();
    assert_eq!(lines.len(), 40);
    assert_eq!(lines[0], "line 16");

    assert_eq!(redact("API_KEY=abc123"), "API_KEY=••••");
    assert_eq!(redact("PASSWORD: hunter2"), "PASSWORD=••••");
    assert_eq!(redact("token=tok_x"), "token=••••");
    assert_eq!(redact("secret: shh"), "secret=••••");
}

#[test]
fn health_serializes_camel_case_with_dates_and_lowercase_status() {
    let timestamp = Utc.with_ymd_and_hms(2026, 2, 3, 4, 5, 6).unwrap();
    let mut health = IndexHealth::new(IndexStatus::Healthy, "ready", "ok");
    health.last_ingest_at = Some(timestamp);
    health.session_counts.insert("claude-code".to_string(), 3);
    let value = serde_json::to_value(&health).unwrap();
    assert_eq!(value["status"], "healthy");
    assert_eq!(value["apiHost"], "127.0.0.1:18787");
    assert_eq!(value["lastIngestAt"], "2026-02-03T04:05:06Z");
    assert_eq!(value["sessionCounts"]["claude-code"], 3);
    assert_eq!(value["logExcerpt"], "");
    let parsed: IndexHealth = serde_json::from_value(value).unwrap();
    assert_eq!(parsed.status, IndexStatus::Healthy);
}

fn sample_session(original_id: &str, agent: AgentKind) -> SessionSummary {
    SessionSummary::new(
        agent,
        original_id.to_string(),
        "project:test".to_string(),
        "/proj".to_string(),
        "Test session".to_string(),
    )
}

fn make_message(
    session_id: &str,
    ordinal: usize,
    role: MessageRole,
    parts: Vec<ContentPart>,
    timestamp: Option<chrono::DateTime<Utc>>,
) -> Message {
    Message {
        id: format!("{session_id}:{ordinal}"),
        session_id: session_id.to_string(),
        ordinal,
        role,
        timestamp,
        model: None,
        content_parts: parts,
        metadata: BTreeMap::new(),
    }
}

fn ingest_fixture() -> (
    tempfile::TempDir,
    HostEnvironment,
    IndexPaths,
    Arc<FakeHTTP>,
    SessionIngest,
) {
    let root = tempdir().unwrap();
    let home = root.path().join("home");
    fs::create_dir_all(&home).unwrap();
    let environment = HostEnvironment::new(home, BTreeMap::new());
    let paths = IndexPaths::standard(&environment);
    write_file(
        &paths.client_env(),
        "CONTEXT_INDEX_BASE_URL=http://127.0.0.1:19999\nCONTEXT_INDEX_API_KEY=uc_ingest_key\nADMIN_API_KEY=admin_should_not_be_used\n",
    );
    let registry = Arc::new(AgentRegistry::standard(&environment));
    let http = Arc::new(FakeHTTP::new());
    let ingest = SessionIngest::new(environment.clone(), paths.clone(), http.clone(), registry);
    (root, environment, paths, http, ingest)
}

#[test]
fn publish_posts_context_and_message_batches_with_auth() {
    let (_root, _environment, paths, http, ingest) = ingest_fixture();
    let session = sample_session("orig-1", AgentKind::ClaudeCode);
    let timestamp = Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap();
    let messages = vec![
        make_message(
            &session.id,
            0,
            MessageRole::User,
            vec![ContentPart::text("hello")],
            Some(timestamp),
        ),
        make_message(
            &session.id,
            1,
            MessageRole::Assistant,
            vec![
                ContentPart::Reasoning {
                    text: "thinking".to_string(),
                },
                ContentPart::text("answer"),
                ContentPart::ToolCall {
                    call: ToolCall {
                        id: Some("call-1".to_string()),
                        name: "Bash".to_string(),
                        input: serde_json::json!({"command": "ls"}),
                        status: None,
                    },
                },
            ],
            None,
        ),
        make_message(
            &session.id,
            2,
            MessageRole::User,
            vec![ContentPart::Unknown {
                kind: "image".to_string(),
                raw: serde_json::json!({"data": "ignored"}),
            }],
            None,
        ),
        make_message(
            &session.id,
            3,
            MessageRole::Assistant,
            vec![ContentPart::ToolResult {
                result: ToolResult {
                    call_id: None,
                    output: "x".repeat(9000),
                    is_error: false,
                    raw: None,
                },
            }],
            None,
        ),
        make_message(
            &session.id,
            4,
            MessageRole::User,
            vec![
                ContentPart::FileReference {
                    file: FileReference {
                        path: "/tmp/a.txt".to_string(),
                        kind: None,
                    },
                },
                ContentPart::text("see file"),
            ],
            None,
        ),
    ];

    let context_id = ingest.publish(&session, &messages).unwrap();
    assert_eq!(context_id, "ctx-1");

    let requests = http.requests();
    assert_eq!(requests.len(), 2);
    let create = &requests[0];
    assert_eq!(create.method, "POST");
    assert_eq!(create.url, "http://127.0.0.1:19999/contexts");
    assert_eq!(create.api_key, "uc_ingest_key");
    let create_body: serde_json::Value = serde_json::from_slice(&create.body).unwrap();
    assert_eq!(
        create_body["metadata"],
        serde_json::json!({
            "source": "claude-code",
            "session_id": "orig-1",
            "project_path": "/proj",
            "berth_origin": session.id,
        })
    );

    let batch = &requests[1];
    assert_eq!(batch.method, "POST");
    assert_eq!(batch.url, "http://127.0.0.1:19999/contexts/ctx-1");
    assert_eq!(batch.api_key, "uc_ingest_key");
    let batch_body: serde_json::Value = serde_json::from_slice(&batch.body).unwrap();
    let items = batch_body.as_array().unwrap();
    assert_eq!(items.len(), 4);

    assert_eq!(items[0]["role"], "user");
    assert_eq!(items[0]["content"]["message"], "hello");
    assert_eq!(items[0]["content"]["event_type"], "user");
    assert_eq!(items[0]["content"]["timestamp"], "2026-01-02T03:04:05Z");
    assert_eq!(items[0]["metadata"]["berth_origin"], session.id);

    assert_eq!(items[1]["role"], "assistant");
    assert_eq!(items[1]["content"]["message"], "thinking\nanswer\nBash");
    assert_eq!(items[1]["content"]["event_type"], "assistant");
    let generated_timestamp = items[1]["content"]["timestamp"].as_str().unwrap();
    assert!(generated_timestamp.ends_with('Z'));
    assert_eq!(generated_timestamp.len(), 20);

    assert_eq!(
        items[2]["content"]["message"]
            .as_str()
            .unwrap()
            .chars()
            .count(),
        8000
    );
    assert_eq!(items[3]["content"]["message"], "/tmp/a.txt\nsee file");

    let state: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(paths.ingest_state()).unwrap()).unwrap();
    assert_eq!(state["claude-code:orig-1"]["contextId"], "ctx-1");

    // Publishing the same session again reuses the stored context id with no new requests.
    let again = ingest.publish(&session, &messages).unwrap();
    assert_eq!(again, "ctx-1");
    assert_eq!(http.requests().len(), 2);

    // Twenty messages get split into batches of 15 and 5.
    let second = sample_session("orig-2", AgentKind::OpenCode);
    let many: Vec<Message> = (0..20)
        .map(|ordinal| {
            make_message(
                &second.id,
                ordinal,
                MessageRole::User,
                vec![ContentPart::text(format!("message {ordinal}"))],
                None,
            )
        })
        .collect();
    let second_id = ingest.publish(&second, &many).unwrap();
    assert_eq!(second_id, "ctx-2");
    let requests = http.requests();
    assert_eq!(requests.len(), 5);
    assert_eq!(requests[2].url, "http://127.0.0.1:19999/contexts");
    assert_eq!(requests[3].url, "http://127.0.0.1:19999/contexts/ctx-2");
    assert_eq!(requests[4].url, "http://127.0.0.1:19999/contexts/ctx-2");
    let first_batch: serde_json::Value = serde_json::from_slice(&requests[3].body).unwrap();
    let second_batch: serde_json::Value = serde_json::from_slice(&requests[4].body).unwrap();
    assert_eq!(first_batch.as_array().unwrap().len(), 15);
    assert_eq!(second_batch.as_array().unwrap().len(), 5);
    assert_eq!(second_batch[0]["content"]["message"], "message 15");
    assert_eq!(second_batch[0]["metadata"]["source"], "opencode");
    assert_eq!(second_batch[0]["metadata"]["session_id"], "orig-2");
    assert!(
        requests
            .iter()
            .all(|request| request.api_key == "uc_ingest_key")
    );

    let state: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(paths.ingest_state()).unwrap()).unwrap();
    assert_eq!(state.as_object().unwrap().len(), 2);
    assert_eq!(state["opencode:orig-2"]["contextId"], "ctx-2");
}

#[test]
fn publish_with_no_messages_still_creates_context() {
    let (_root, _environment, paths, http, ingest) = ingest_fixture();
    let session = sample_session("orig-empty", AgentKind::Codex);
    let context_id = ingest.publish(&session, &[]).unwrap();
    assert_eq!(context_id, "ctx-1");
    assert_eq!(http.requests().len(), 1);
    assert_eq!(http.requests()[0].url, "http://127.0.0.1:19999/contexts");
    let state: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(paths.ingest_state()).unwrap()).unwrap();
    assert_eq!(state["codex:orig-empty"]["contextId"], "ctx-1");
}

#[test]
fn publish_reports_context_and_batch_rejections_without_saving_state() {
    let (_root, _environment, paths, http, ingest) = ingest_fixture();
    let session = sample_session("orig-fail", AgentKind::ClaudeCode);
    let messages = vec![make_message(
        &session.id,
        0,
        MessageRole::User,
        vec![ContentPart::text("hello")],
        None,
    )];

    http.set_context_status(401);
    let error = ingest.publish(&session, &messages).unwrap_err();
    assert_eq!(error.to_string(), "UltraContext rejected a new context.");
    assert_eq!(http.requests().len(), 1);
    assert!(!paths.ingest_state().exists());

    http.set_context_status(200);
    http.set_batch_status(500);
    let error = ingest.publish(&session, &messages).unwrap_err();
    assert_eq!(error.to_string(), "UltraContext rejected a message batch.");
    assert_eq!(http.requests().len(), 5);
    assert!(!paths.ingest_state().exists());
}

#[test]
fn ingest_new_sessions_is_a_noop_for_isolated_home() {
    let root = tempdir().unwrap();
    let home = root.path().join("isolated");
    fs::create_dir_all(&home).unwrap();
    let mut variables = BTreeMap::new();
    variables.insert(
        "BERTH_HOME".to_string(),
        home.to_string_lossy().to_string(),
    );
    let environment = HostEnvironment::new(home, variables);
    let paths = IndexPaths::standard(&environment);
    let registry = Arc::new(AgentRegistry::standard(&environment));
    let http = Arc::new(FakeHTTP::new());
    let ingest = SessionIngest::new(environment, paths, http.clone(), registry);
    let counts = ingest.ingest_new_sessions().unwrap();
    assert!(counts.is_empty());
    assert!(http.requests().is_empty());
}

#[test]
fn live_process_runner_captures_output_and_times_out() {
    let runner = LiveIndexProcessRunner::new();
    let result = runner
        .run(
            Path::new("/bin/sh"),
            &[
                "-c".to_string(),
                "echo hello; echo oops 1>&2; exit 3".to_string(),
            ],
            None,
            None,
        )
        .unwrap();
    assert_eq!(result.exit_code, 3);
    assert_eq!(result.stdout, "hello\n");
    assert_eq!(result.stderr, "oops\n");
    assert!(!result.timed_out);
    assert!(!result.truncated);

    let started = std::time::Instant::now();
    let timed = berth_core::remote::run_process(
        Path::new("/bin/sleep"),
        &["5".to_string()],
        None,
        None,
        Some(Duration::from_millis(150)),
        1024,
    )
    .unwrap();
    assert!(timed.timed_out);
    assert_ne!(timed.exit_code, 0);
    assert!(started.elapsed() < Duration::from_secs(4));

    let truncated = berth_core::remote::run_process(
        Path::new("/bin/sh"),
        &["-c".to_string(), "printf 'abcdefghij'".to_string()],
        None,
        None,
        None,
        4,
    )
    .unwrap();
    assert!(truncated.truncated);
    assert_eq!(truncated.stdout, "abcd");
}

#[test]
fn live_http_client_returns_status_codes_from_a_local_server() {
    // Verify the live client sends Authorization and surfaces non-2xx statuses without treating
    // them as transport errors. Uses a tiny Python HTTP server when available.
    let python = Command::new("python3").arg("--version").output();
    if python.is_err() {
        return;
    }
    let root = tempdir().unwrap();
    let script = root.path().join("server.py");
    let port_file = root.path().join("port");
    write_file(
        &script,
        &format!(
            r#"import http.server, socketserver, pathlib, sys
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        auth = self.headers.get('Authorization')
        body = (auth or '').encode()
        self.send_response(401 if self.path == '/unauthorized' else 200)
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def do_POST(self):
        n = int(self.headers.get('Content-Length', '0'))
        data = self.rfile.read(n)
        self.send_response(201)
        self.send_header('Content-Length', str(len(data)))
        self.end_headers()
        self.wfile.write(data)
    def log_message(self, *args):
        pass
s = socketserver.TCPServer(('127.0.0.1', 0), H)
pathlib.Path(r'{}').write_text(str(s.server_address[1]))
s.serve_forever()
"#,
            port_file.to_string_lossy()
        ),
    );
    let mut child = Command::new("python3").arg(&script).spawn().unwrap();
    let mut port = None;
    for _ in 0..100 {
        if let Ok(text) = fs::read_to_string(&port_file) {
            if let Ok(parsed) = text.trim().parse::<u16>() {
                port = Some(parsed);
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let Some(port) = port else {
        let _ = child.kill();
        let _ = child.wait();
        return;
    };
    let client = berth_core::remote::LiveIndexHTTPClient::new();
    let result = client
        .get(&format!("http://127.0.0.1:{port}/health"), "uc_live_key")
        .unwrap();
    assert_eq!(result.0, 200);
    assert_eq!(String::from_utf8(result.1).unwrap(), "Bearer uc_live_key");

    let unauthorized = client
        .get(
            &format!("http://127.0.0.1:{port}/unauthorized"),
            "uc_live_key",
        )
        .unwrap();
    assert_eq!(unauthorized.0, 401);

    let posted = client
        .post(
            &format!("http://127.0.0.1:{port}/contexts"),
            "uc_live_key",
            b"{\"ok\":true}",
        )
        .unwrap();
    assert_eq!(posted.0, 201);
    assert_eq!(posted.1, b"{\"ok\":true}");

    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn network_install_downloads_stack_installs_cli_provisions_key_and_starts_node_daemon() {
    let root = tempdir().unwrap();
    let home = root.path().join("home");
    fs::create_dir_all(&home).unwrap();
    let bin = root.path().join("bin");
    write_executable(&bin.join("node"));
    write_executable(&bin.join("npm"));
    write_executable(&bin.join("docker"));
    write_executable(&bin.join("docker-compose"));
    let mut variables = BTreeMap::new();
    variables.insert("PATH".to_string(), bin.to_string_lossy().to_string());
    let environment = HostEnvironment::new(home.clone(), variables);
    let paths = IndexPaths::standard(&environment);
    let runner = Arc::new(FakeRunner::new());
    let http = Arc::new(FakeHTTP::new());
    let mut runtime = make_runtime(environment, paths.clone(), runner.clone(), http.clone());

    let health = runtime.ensure_ready().unwrap();
    assert_eq!(health.status, IndexStatus::Healthy);
    assert_eq!(health.step, "ready");
    assert_eq!(health.detail, "UltraContext is healthy.");

    assert!(paths.source_directory().join("Dockerfile.api").is_file());
    assert!(paths.source_directory().join("package.json").is_file());
    assert!(paths.schema_file().is_file());
    let compose = fs::read_to_string(paths.compose_file()).unwrap();
    assert!(compose.contains(&paths.database_directory().to_string_lossy().to_string()));
    assert!(compose.contains(&paths.schema_file().to_string_lossy().to_string()));
    let config = fs::read_to_string(paths.config_env()).unwrap();
    assert!(config.contains("POSTGRES_PASSWORD="));
    assert!(config.contains("ULTRACONTEXT_ADMIN_KEY="));
    assert!(config.contains("ULTRACONTEXT_BASE_URL=http://127.0.0.1:18787"));
    let client = fs::read_to_string(paths.client_env()).unwrap();
    assert!(client.contains("ULTRACONTEXT_API_KEY=uc_live_generated"));
    assert!(paths.cli_sync_entry().is_file());
    assert!(!paths.api_key_pending_marker().exists());

    let calls = runner.calls();
    let npm_call = calls
        .iter()
        .find(|call| call.executable.ends_with("npm"))
        .expect("npm install call");
    assert!(npm_call.arguments.contains(&"--ignore-scripts".to_string()));
    assert!(npm_call
        .arguments
        .contains(&format!("ultracontext@{ULTRACONTEXT_CLI_VERSION}").to_string()));
    assert!(calls.iter().any(|call| call.executable.ends_with("docker") && call.arguments == ["info"]));
    assert!(calls
        .iter()
        .any(|call| call.executable.ends_with("docker-compose")
            && call.arguments.ends_with(&["up".to_string(), "-d".to_string()])));

    let spawns = runner.spawns();
    assert_eq!(spawns.len(), 1);
    assert_eq!(spawns[0].executable, bin.join("node"));
    assert_eq!(
        spawns[0].arguments,
        vec![
            paths.cli_sync_entry().to_string_lossy().to_string(),
            "--daemon".to_string()
        ]
    );
    assert_eq!(
        spawns[0].environment.get("ULTRACONTEXT_API_KEY").map(String::as_str),
        Some("uc_live_generated")
    );
    assert_eq!(
        spawns[0].environment.get("DAEMON_BOOTSTRAP_MODE").map(String::as_str),
        Some("all")
    );

    let requests = http.requests();
    assert!(requests.iter().any(|request| request.url == ULTRACONTEXT_STACK_URL));
    let key_request = requests
        .iter()
        .find(|request| request.url == "http://127.0.0.1:18787/v1/keys")
        .expect("key provisioning request");
    let config_map: BTreeMap<String, String> = config
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
    assert_eq!(
        key_request.api_key,
        config_map.get("ULTRACONTEXT_ADMIN_KEY").cloned().unwrap()
    );
    assert!(requests
        .iter()
        .any(|request| request.url == "http://127.0.0.1:18787/mcp"
            && request.api_key == "uc_live_generated"));
}

#[test]
fn ensure_ready_requires_node_when_cli_cannot_be_installed() {
    let root = tempdir().unwrap();
    let home = root.path().join("home");
    fs::create_dir_all(&home).unwrap();
    let environment = HostEnvironment::new(home, BTreeMap::new());
    let paths = IndexPaths::standard(&environment);
    let runner = Arc::new(FakeRunner::new());
    let http = Arc::new(FakeHTTP::new());
    let mut runtime = make_runtime(environment, paths, runner, http);
    let error = runtime.ensure_ready().unwrap_err();
    assert!(error.to_string().contains("Node.js 22"), "{error}");
    let health = runtime.health();
    assert_eq!(health.status, IndexStatus::Failed);
    assert_eq!(health.step, "cli");
}

#[test]
fn ingest_new_sessions_appends_messages_when_a_session_grows() {
    let root = tempdir().unwrap();
    let home = root.path().join("home");
    fs::create_dir_all(&home).unwrap();
    let environment = HostEnvironment::new(home.clone(), BTreeMap::new());
    let paths = IndexPaths::standard(&environment);
    write_file(
        &paths.client_env(),
        "ULTRACONTEXT_BASE_URL=http://127.0.0.1:19999\nULTRACONTEXT_API_KEY=uc_ingest_key\n",
    );
    let project = home.join(".claude/projects/-Users-test-my-app");
    fs::create_dir_all(&project).unwrap();
    let session_path = project.join("11111111-1111-4111-8111-111111111111.jsonl");
    let first = "{\"parentUuid\":null,\"isSidechain\":false,\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"First prompt\"},\"uuid\":\"u1\",\"timestamp\":\"2026-01-01T10:00:01.000Z\",\"cwd\":\"/Users/test/my-app\",\"sessionId\":\"11111111-1111-4111-8111-111111111111\"}\n{\"type\":\"assistant\",\"message\":{\"id\":\"m1\",\"model\":\"claude-opus-test\",\"role\":\"assistant\",\"content\":[{\"type\":\"text\",\"text\":\"First answer\"}]},\"uuid\":\"a1\",\"timestamp\":\"2026-01-01T10:00:02.000Z\",\"cwd\":\"/Users/test/my-app\",\"sessionId\":\"11111111-1111-4111-8111-111111111111\"}\n";
    fs::write(&session_path, first).unwrap();

    let registry = Arc::new(AgentRegistry::standard(&environment));
    let http = Arc::new(FakeHTTP::new());
    let ingest = SessionIngest::new(environment.clone(), paths.clone(), http.clone(), registry);

    let counts = ingest.ingest_new_sessions().unwrap();
    assert_eq!(counts.get("claude-code"), Some(&1));
    let requests = http.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].url, "http://127.0.0.1:19999/contexts");
    assert_eq!(requests[1].url, "http://127.0.0.1:19999/contexts/ctx-1");
    let state: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(paths.ingest_state()).unwrap()).unwrap();
    let entry = &state["claude-code:11111111-1111-4111-8111-111111111111"];
    assert_eq!(entry["contextId"], "ctx-1");
    assert_eq!(entry["messageCount"], 2);

    let appended = "{\"parentUuid\":\"a1\",\"isSidechain\":false,\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"Second prompt\"},\"uuid\":\"u2\",\"timestamp\":\"2026-01-01T10:00:03.000Z\",\"cwd\":\"/Users/test/my-app\",\"sessionId\":\"11111111-1111-4111-8111-111111111111\"}\n";
    {
        let mut file = fs::OpenOptions::new().append(true).open(&session_path).unwrap();
        file.write_all(appended.as_bytes()).unwrap();
    }

    let counts = ingest.ingest_new_sessions().unwrap();
    assert_eq!(counts.get("claude-code"), Some(&1));
    let requests = http.requests();
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[2].method, "POST");
    assert_eq!(requests[2].url, "http://127.0.0.1:19999/contexts/ctx-1");
    let batch: serde_json::Value = serde_json::from_slice(&requests[2].body).unwrap();
    let items = batch.as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["content"]["message"], "Second prompt");
    let state: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(paths.ingest_state()).unwrap()).unwrap();
    assert_eq!(
        state["claude-code:11111111-1111-4111-8111-111111111111"]["messageCount"],
        3
    );

    // Unchanged session produces no further requests.
    ingest.ingest_new_sessions().unwrap();
    assert_eq!(http.requests().len(), 3);
}

#[test]
fn publish_strips_nul_characters_that_postgres_jsonb_rejects() {
    let (_root, _environment, _paths, http, ingest) = ingest_fixture();
    let session = sample_session("orig-nul", AgentKind::ClaudeCode);
    let messages = vec![make_message(
        &session.id,
        0,
        MessageRole::User,
        vec![ContentPart::text("before\u{0}after")],
        None,
    )];
    ingest.publish(&session, &messages).unwrap();
    let requests = http.requests();
    let batch: serde_json::Value = serde_json::from_slice(&requests[1].body).unwrap();
    assert_eq!(batch[0]["content"]["message"], "beforeafter");
}
