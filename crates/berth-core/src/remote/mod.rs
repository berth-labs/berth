//! UltraContext runtime and session ingest. Secrets stay in files and are never logged
//! or returned in health details.

pub const ULTRACONTEXT_STACK_COMMIT: &str = "fb93eb8d966f0b4119698b37ea524ff9144c4caf";
pub const ULTRACONTEXT_CLI_VERSION: &str = "1.6.0";
pub const ULTRACONTEXT_STACK_URL: &str =
    "https://github.com/ultracontext/ultracontext/archive/fb93eb8d966f0b4119698b37ea524ff9144c4caf.tar.gz";
const ULTRACONTEXT_DOCKERFILE: &str = r#"FROM node:22-bookworm-slim

RUN corepack enable && corepack prepare pnpm@10.28.1 --activate

WORKDIR /app
COPY pnpm-lock.yaml pnpm-workspace.yaml package.json ./
COPY apps ./apps
COPY packages ./packages

RUN pnpm install --frozen-lockfile

WORKDIR /app/apps/api
ENV PORT=8787
EXPOSE 8787

CMD ["pnpm", "exec", "tsx", "src/server.ts"]
"#;
const ULTRACONTEXT_DOCKERIGNORE: &str = ".git
apps/docs
apps/python-sdk
**/*.md
**/node_modules
**/.DS_Store
";

use crate::agents::{AgentAdapter, AgentRegistry, CoreError, CoreResult};
use crate::environment::HostEnvironment;
use crate::models::*;
use chrono::{DateTime, SecondsFormat, Utc};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

// MARK: - Paths

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IndexPaths {
    pub home: PathBuf,
}

impl IndexPaths {
    pub fn new(home: impl Into<PathBuf>) -> Self {
        Self { home: home.into() }
    }

    pub fn standard(environment: &HostEnvironment) -> Self {
        Self::new(environment.home_directory.join(".berth"))
    }

    pub fn index_root(&self) -> PathBuf {
        self.home.join("index")
    }

    pub fn database_directory(&self) -> PathBuf {
        self.index_root().join("db")
    }

    pub fn config_directory(&self) -> PathBuf {
        self.index_root().join("config")
    }

    pub fn config_env(&self) -> PathBuf {
        self.config_directory().join(".env")
    }

    pub fn client_env(&self) -> PathBuf {
        self.home.join("env")
    }

    pub fn env(&self) -> PathBuf {
        self.client_env()
    }

    pub fn logs(&self) -> PathBuf {
        self.home.join("logs")
    }

    pub fn skills(&self) -> PathBuf {
        self.home.join("skills")
    }

    pub fn compose_file(&self) -> PathBuf {
        self.index_root().join("docker-compose.yml")
    }

    pub fn ingest_state(&self) -> PathBuf {
        self.home.join("ingest-state.json")
    }

    pub fn ingest_log(&self) -> PathBuf {
        self.logs().join("ingest.log")
    }

    pub fn daemon_log(&self) -> PathBuf {
        self.logs().join("daemon.log")
    }

    pub fn runtime_log(&self) -> PathBuf {
        self.logs().join("runtime.log")
    }

    pub fn source_directory(&self) -> PathBuf {
        self.index_root().join("src")
    }

    pub fn schema_file(&self) -> PathBuf {
        self.index_root().join("schema/init.sql")
    }

    pub fn cli_directory(&self) -> PathBuf {
        self.home.join("ultracontext")
    }

    pub fn cli_sync_entry(&self) -> PathBuf {
        self.cli_directory()
            .join("node_modules/ultracontext/dist/cli/sdk-sync.mjs")
    }

    pub fn api_key_pending_marker(&self) -> PathBuf {
        self.home.join(".ultracontext-key-pending")
    }

    /// The UltraContext runtime is skipped for isolated homes.
    pub fn requires_runtime(&self) -> bool {
        std::env::var_os("BERTH_HOME").is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexSecrets {
    pub base_url: String,
    pub api_key: String,
    pub daemon_path: Option<String>,
}

impl IndexSecrets {
    pub fn load(paths: &IndexPaths) -> CoreResult<Self> {
        let mut values = Self::parse_env(&paths.client_env())?;
        values.extend(Self::parse_env(&paths.config_env())?);
        let base = values
            .iter()
            .rev()
            .find(|(key, _)| key.ends_with("BASE_URL"))
            .map(|(_, value)| value.clone())
            .unwrap_or_else(|| "http://127.0.0.1:18787".to_string());
        let api_key = values
            .iter()
            .rev()
            .find(|(key, _)| key.ends_with("API_KEY") && !key.contains("ADMIN"))
            .map(|(_, value)| value.clone())
            .unwrap_or_default();
        let daemon_path = values
            .iter()
            .rev()
            .find(|(key, _)| key == "ULTRACONTEXT_DAEMON" || key == "CONTEXT_INDEX_DAEMON")
            .map(|(_, value)| value.clone());
        if !valid_base_url(&base) {
            return Err(CoreError::msg("UltraContext URL is invalid."));
        }
        Ok(Self {
            base_url: base,
            api_key,
            daemon_path,
        })
    }

    pub fn parse_env(path: &Path) -> CoreResult<Vec<(String, String)>> {
        if !path.exists() {
            return Ok(Vec::new());
        }
        let text = fs::read_to_string(path)?;
        let mut out = Vec::new();
        for line in text.split('\n') {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if let Some((key, value)) = trimmed.split_once('=') {
                out.push((key.to_string(), value.to_string()));
            }
        }
        Ok(out)
    }
}

fn valid_base_url(value: &str) -> bool {
    !value.is_empty()
        && !value.chars().any(char::is_whitespace)
        && value.parse::<ureq::http::Uri>().is_ok()
}

fn join_url(base: &str, path: &str) -> String {
    format!(
        "{}/{}",
        base.trim_end_matches('/'),
        path.trim_start_matches('/')
    )
}

/// Returns the canonical UltraContext MCP URL and API key for harness projection.
pub fn ultracontext_endpoint(environment: &HostEnvironment) -> (String, String) {
    let paths = IndexPaths::standard(environment);
    match IndexSecrets::load(&paths) {
        Ok(secrets) => (join_url(&secrets.base_url, "mcp"), secrets.api_key),
        Err(_) => ("http://127.0.0.1:18787/mcp".to_string(), String::new()),
    }
}

// MARK: - Health types

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IndexStatus {
    Stopped,
    Starting,
    Healthy,
    Failed,
}

impl IndexStatus {
    pub fn raw(self) -> &'static str {
        match self {
            IndexStatus::Stopped => "stopped",
            IndexStatus::Starting => "starting",
            IndexStatus::Healthy => "healthy",
            IndexStatus::Failed => "failed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexHealth {
    pub status: IndexStatus,
    pub step: String,
    pub detail: String,
    pub api_host: String,
    pub last_ingest_at: Option<DateTime<Utc>>,
    pub session_counts: BTreeMap<String, usize>,
    pub log_excerpt: String,
}

impl IndexHealth {
    pub fn new(status: IndexStatus, step: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            status,
            step: step.into(),
            detail: detail.into(),
            api_host: "127.0.0.1:18787".to_string(),
            last_ingest_at: None,
            session_counts: BTreeMap::new(),
            log_excerpt: String::new(),
        }
    }
}

impl Default for IndexHealth {
    fn default() -> Self {
        Self::new(IndexStatus::Stopped, "idle", "UltraContext is not running.")
    }
}

// MARK: - Process runner

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessResult {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    pub truncated: bool,
    pub duration: Duration,
}

pub trait DaemonProcess: Send {
    fn pid(&self) -> u32;
    fn is_running(&mut self) -> bool;
    fn terminate(&mut self);
}

pub trait IndexProcessRunner: Send + Sync {
    fn run(
        &self,
        executable: &Path,
        arguments: &[String],
        environment: Option<&BTreeMap<String, String>>,
        cwd: Option<&Path>,
    ) -> CoreResult<ProcessResult>;

    fn spawn_daemon(
        &self,
        executable: &Path,
        arguments: &[String],
        environment: &BTreeMap<String, String>,
        log_path: &Path,
    ) -> CoreResult<Box<dyn DaemonProcess>> {
        spawn_live_daemon(executable, arguments, environment, log_path)
    }
}

#[derive(Debug)]
struct LiveDaemonProcess {
    child: Child,
    pid: u32,
}

impl DaemonProcess for LiveDaemonProcess {
    fn pid(&self) -> u32 {
        self.pid
    }

    fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    fn terminate(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct LiveIndexProcessRunner;

impl LiveIndexProcessRunner {
    pub fn new() -> Self {
        Self
    }
}

impl IndexProcessRunner for LiveIndexProcessRunner {
    fn run(
        &self,
        executable: &Path,
        arguments: &[String],
        environment: Option<&BTreeMap<String, String>>,
        cwd: Option<&Path>,
    ) -> CoreResult<ProcessResult> {
        run_process(
            executable,
            arguments,
            environment,
            cwd,
            Some(Duration::from_secs(60)),
            2_000_000,
        )
    }
}

#[derive(Default)]
struct OutputBuffer {
    data: Vec<u8>,
    truncated: bool,
}

fn read_stream<R: Read>(
    mut reader: R,
    shared: Arc<Mutex<OutputBuffer>>,
    limit: usize,
    done: mpsc::Sender<()>,
) {
    let mut buffer = [0u8; 8192];
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => {
                if let Ok(mut output) = shared.lock() {
                    if output.data.len() < limit {
                        let remaining = limit - output.data.len();
                        let take = count.min(remaining);
                        output.data.extend_from_slice(&buffer[..take]);
                        if take < count {
                            output.truncated = true;
                        }
                    } else {
                        output.truncated = true;
                    }
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    let _ = done.send(());
}

fn snapshot_output(shared: &Arc<Mutex<OutputBuffer>>) -> (String, bool) {
    match shared.lock() {
        Ok(output) => (
            String::from_utf8_lossy(&output.data).to_string(),
            output.truncated,
        ),
        Err(_) => (String::new(), false),
    }
}

/// Runs an external command without a shell, with captured size-limited output and an optional
/// timeout. Output pipes held open by a grandchild are abandoned after a short grace period.
pub fn run_process(
    executable: &Path,
    arguments: &[String],
    environment: Option<&BTreeMap<String, String>>,
    cwd: Option<&Path>,
    timeout: Option<Duration>,
    output_limit: usize,
) -> CoreResult<ProcessResult> {
    let started = Instant::now();
    let mut command = Command::new(executable);
    command.args(arguments);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(environment) = environment {
        command.env_clear();
        command.envs(environment);
    }
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    let mut child = command
        .spawn()
        .map_err(|error| CoreError::msg(format!("Could not start process: {error}")))?;

    let shared_stdout = Arc::new(Mutex::new(OutputBuffer::default()));
    let shared_stderr = Arc::new(Mutex::new(OutputBuffer::default()));
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let mut handles = Vec::new();

    if let Some(stdout) = child.stdout.take() {
        let shared = Arc::clone(&shared_stdout);
        let done = done_tx.clone();
        handles.push(std::thread::spawn(move || {
            read_stream(stdout, shared, output_limit, done)
        }));
    }
    if let Some(stderr) = child.stderr.take() {
        let shared = Arc::clone(&shared_stderr);
        let done = done_tx.clone();
        handles.push(std::thread::spawn(move || {
            read_stream(stderr, shared, output_limit, done)
        }));
    }
    drop(done_tx);

    let mut timed_out = false;
    let exit_status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if let Some(limit) = timeout {
                    if started.elapsed() >= limit {
                        timed_out = true;
                        let _ = child.kill();
                        break child.wait().ok();
                    }
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(error) => return Err(CoreError::Io(error)),
        }
    };

    let exit_code = exit_status.and_then(|status| status.code()).unwrap_or(-1);

    let mut open_streams = handles.len();
    let grace_deadline = Instant::now() + Duration::from_secs(2);
    while open_streams > 0 {
        let remaining = grace_deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        match done_rx.recv_timeout(remaining) {
            Ok(()) => open_streams -= 1,
            Err(mpsc::RecvTimeoutError::Timeout) => break,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    if open_streams == 0 {
        for handle in handles {
            let _ = handle.join();
        }
    }

    let (stdout, stdout_truncated) = snapshot_output(&shared_stdout);
    let (stderr, stderr_truncated) = snapshot_output(&shared_stderr);
    Ok(ProcessResult {
        exit_code,
        stdout,
        stderr,
        timed_out,
        truncated: stdout_truncated || stderr_truncated,
        duration: started.elapsed(),
    })
}

fn spawn_live_daemon(
    executable: &Path,
    arguments: &[String],
    environment: &BTreeMap<String, String>,
    log_path: &Path,
) -> CoreResult<Box<dyn DaemonProcess>> {
    if let Some(parent) = log_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)?;
    }
    let stdout_file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)?;
    let stderr_file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)?;
    let mut command = Command::new(executable);
    command.args(arguments);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::from(stdout_file))
        .stderr(Stdio::from(stderr_file));
    command.env_clear();
    command.envs(environment);
    let child = command
        .spawn()
        .map_err(|error| CoreError::msg(format!("Could not start process: {error}")))?;
    let pid = child.id();
    Ok(Box::new(LiveDaemonProcess { child, pid }))
}

// MARK: - HTTP client

pub trait IndexHTTPClient: Send + Sync {
    fn get(&self, url: &str, api_key: &str) -> CoreResult<(u16, Vec<u8>)>;
    fn post(&self, url: &str, api_key: &str, body: &[u8]) -> CoreResult<(u16, Vec<u8>)>;
}

#[derive(Debug, Clone, Copy, Default)]
pub struct LiveIndexHTTPClient;

impl LiveIndexHTTPClient {
    pub fn new() -> Self {
        Self
    }
}

impl IndexHTTPClient for LiveIndexHTTPClient {
    fn get(&self, url: &str, api_key: &str) -> CoreResult<(u16, Vec<u8>)> {
        let mut request = ureq::get(url).header("Accept", "*/*");
        if !api_key.is_empty() {
            request = request.header("Authorization", format!("Bearer {api_key}").as_str());
        }
        let response = request
            .config()
            .http_status_as_error(false)
            .build()
            .call()
            .map_err(|error| CoreError::msg(format!("HTTP request failed: {error}")))?;
        let status = response.status().as_u16();
        let mut response = response;
        let body = response
            .body_mut()
            .read_to_vec()
            .map_err(|error| CoreError::msg(format!("HTTP response failed: {error}")))?;
        Ok((status, body))
    }

    fn post(&self, url: &str, api_key: &str, body: &[u8]) -> CoreResult<(u16, Vec<u8>)> {
        let authorization = format!("Bearer {api_key}");
        let response = ureq::post(url)
            .header("Authorization", authorization.as_str())
            .header("Accept", "application/json")
            .header("Content-Type", "application/json")
            .config()
            .http_status_as_error(false)
            .build()
            .send(body)
            .map_err(|error| CoreError::msg(format!("HTTP request failed: {error}")))?;
        let status = response.status().as_u16();
        let mut response = response;
        let response_body = response
            .body_mut()
            .read_to_vec()
            .map_err(|error| CoreError::msg(format!("HTTP response failed: {error}")))?;
        Ok((status, response_body))
    }
}

// MARK: - Helpers

fn is_executable_file(path: &Path) -> bool {
    let Ok(metadata) = fs::metadata(path) else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn find_executable(
    name: &str,
    environment: &HostEnvironment,
    extra_directories: &[PathBuf],
) -> Option<PathBuf> {
    let mut directories: Vec<PathBuf> = Vec::new();
    directories.extend(extra_directories.iter().cloned());
    if let Some(path_value) = environment.variables.get("PATH") {
        for entry in path_value.split(':') {
            if !entry.is_empty() {
                directories.push(PathBuf::from(entry));
            }
        }
    }
    for default in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"] {
        directories.push(PathBuf::from(default));
    }
    directories.push(environment.home_directory.join(".local/bin"));
    for directory in directories {
        let candidate = directory.join(name);
        if is_executable_file(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn copy_entry_recursive(from: &Path, to: &Path) -> std::io::Result<()> {
    let metadata = fs::symlink_metadata(from)?;
    if metadata.file_type().is_symlink() {
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)?;
        }
        let target = fs::read_link(from)?;
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(target, to)?;
        }
        #[cfg(not(unix))]
        {
            let _ = target;
            fs::copy(from, to)?;
        }
        return Ok(());
    }
    if metadata.is_dir() {
        fs::create_dir_all(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            copy_entry_recursive(&entry.path(), &to.join(entry.file_name()))?;
        }
        return Ok(());
    }
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(from, to)?;
    Ok(())
}

fn atomic_write(destination: &Path, bytes: &[u8]) -> CoreResult<()> {
    let parent = destination
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let file_name = destination
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".to_string());
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp = parent.join(format!(
        ".{file_name}.berth-tmp-{}-{sequence}",
        std::process::id()
    ));
    let result = (|| -> std::io::Result<()> {
        fs::write(&temp, bytes)?;
        fs::rename(&temp, destination)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.map_err(CoreError::from)
}

fn make_symlink(target: &Path, link: &Path) -> CoreResult<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link)?;
        Ok(())
    }
    #[cfg(not(unix))]
    {
        fs::copy(target, link)?;
        Ok(())
    }
}

/// Redacts API keys, passwords, tokens, secrets, and bearer values from log text.
pub fn redact(text: &str) -> String {
    let mut out = text.to_string();
    if let Ok(regex) = Regex::new(r"(?i)(api[_-]?key|password|token|secret)\s*[:=]\s*\S+") {
        out = regex.replace_all(&out, "${1}=••••").to_string();
    }
    if let Ok(regex) =
        Regex::new(r#"(?i)("(?:api[_-]?key|password|token|secret)"\s*[:=]\s*)"[^"]*""#)
    {
        out = regex.replace_all(&out, "${1}\"••••\"").to_string();
    }
    if let Ok(regex) = Regex::new(r"(?i)('(?:api[_-]?key|password|token|secret)'\s*[:=]\s*)'[^']*'")
    {
        out = regex.replace_all(&out, "${1}'••••'").to_string();
    }
    if let Ok(regex) = Regex::new(r"(?i)(Bearer\s+)\S+") {
        out = regex.replace_all(&out, "${1}••••").to_string();
    }
    out
}

// MARK: - IndexRuntime

pub struct IndexRuntime {
    environment: HostEnvironment,
    pub paths: IndexPaths,
    processes: Arc<dyn IndexProcessRunner>,
    http: Arc<dyn IndexHTTPClient>,
    last_health: IndexHealth,
    daemon: Option<Box<dyn DaemonProcess>>,
    health_poll_attempts: usize,
    health_poll_interval: Duration,
}

impl IndexRuntime {
    pub fn new(environment: HostEnvironment) -> Self {
        let paths = IndexPaths::standard(&environment);
        Self::with_dependencies(
            environment,
            Some(paths),
            Arc::new(LiveIndexProcessRunner::new()),
            Arc::new(LiveIndexHTTPClient::new()),
        )
    }

    pub fn with_dependencies(
        environment: HostEnvironment,
        paths: Option<IndexPaths>,
        processes: Arc<dyn IndexProcessRunner>,
        http: Arc<dyn IndexHTTPClient>,
    ) -> Self {
        let paths = paths.unwrap_or_else(|| IndexPaths::standard(&environment));
        Self {
            environment,
            paths,
            processes,
            http,
            last_health: IndexHealth::default(),
            daemon: None,
            health_poll_attempts: 30,
            health_poll_interval: Duration::from_secs(1),
        }
    }

    pub fn with_health_polling(mut self, attempts: usize, interval: Duration) -> Self {
        self.health_poll_attempts = attempts;
        self.health_poll_interval = interval;
        self
    }

    pub fn health(&self) -> IndexHealth {
        self.last_health.clone()
    }

    pub fn daemon_pid(&self) -> Option<u32> {
        self.daemon.as_ref().map(|child| child.pid())
    }

    fn is_isolated_home(&self) -> bool {
        !self.paths.requires_runtime()
            || self.environment.variables.contains_key("BERTH_HOME")
    }

    pub fn ensure_ready(&mut self) -> CoreResult<IndexHealth> {
        if self.is_isolated_home() {
            self.last_health = IndexHealth::new(
                IndexStatus::Healthy,
                "isolated",
                "Isolated home skips UltraContext.",
            );
            return Ok(self.last_health.clone());
        }
        if let Err(error) = self.ensure_ready_inner() {
            let step = self.last_health.step.clone();
            let detail = redact(&error.to_string());
            self.last_health = IndexHealth::new(IndexStatus::Failed, step, detail);
            return Err(error);
        }
        Ok(self.last_health.clone())
    }

    fn ensure_ready_inner(&mut self) -> CoreResult<()> {
        self.last_health = IndexHealth::new(
            IndexStatus::Starting,
            "install",
            "Preparing UltraContext.",
        );
        self.install_if_needed()?;
        self.ensure_cli()?;
        self.ensure_engine()?;
        self.compose_up()?;
        self.wait_for_api()?;
        if self.paths.api_key_pending_marker().exists() {
            self.provision_api_key()?;
        }
        self.verify_mcp()?;
        self.start_daemon()?;
        self.last_health =
            IndexHealth::new(IndexStatus::Healthy, "ready", "UltraContext is healthy.");
        self.last_health.log_excerpt = self.recent_logs();
        Ok(())
    }

    pub fn start(&mut self) -> CoreResult<IndexHealth> {
        self.ensure_ready()
    }

    pub fn stop(&mut self) -> CoreResult<IndexHealth> {
        if let Some(mut child) = self.daemon.take() {
            child.terminate();
        }
        if let Some(pid) = self.external_daemon_pid() {
            let _ = self.processes.run(
                Path::new("/bin/kill"),
                &["-TERM".to_string(), pid.to_string()],
                None,
                None,
            );
            for _ in 0..20 {
                if !pid_is_alive(pid) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        if !self.paths.compose_file().exists() {
            self.last_health = IndexHealth::new(
                IndexStatus::Stopped,
                "stop",
                "UltraContext is not installed.",
            );
            return Ok(self.last_health.clone());
        }
        let arguments = vec!["down".to_string()];
        if let Err(error) = self.compose(&arguments) {
            let detail = redact(&error.to_string());
            self.last_health = IndexHealth::new(IndexStatus::Failed, "stop", detail);
            return Err(error);
        }
        self.last_health =
            IndexHealth::new(IndexStatus::Stopped, "stop", "UltraContext stopped.");
        Ok(self.last_health.clone())
    }

    pub fn restart(&mut self) -> CoreResult<IndexHealth> {
        self.stop()?;
        self.start()
    }

    pub fn recent_logs(&self) -> String {
        let paths = [
            self.paths.runtime_log(),
            self.paths.ingest_log(),
            self.paths.daemon_log(),
        ];
        let mut pieces = Vec::new();
        for path in paths {
            if let Ok(text) = fs::read_to_string(path) {
                pieces.push(text);
            }
        }
        let joined = pieces.join("\n");
        let redacted = redact(&joined);
        let lines: Vec<&str> = redacted
            .split('\n')
            .filter(|line| !line.is_empty())
            .collect();
        let start = lines.len().saturating_sub(40);
        lines[start..].join("\n")
    }

    fn install_if_needed(&mut self) -> CoreResult<()> {
        fs::create_dir_all(&self.paths.home)?;
        fs::create_dir_all(self.paths.logs())?;
        fs::create_dir_all(self.paths.skills())?;
        if self.paths.compose_file().exists() {
            self.rewrite_compose_volumes()?;
            self.ensure_env_files()?;
            return Ok(());
        }
        let candidates = [
            self.environment.home_directory.join(".agents/ultracontext"),
            self.environment.home_directory.join(".ultracontext"),
        ];
        let source = candidates
            .into_iter()
            .find(|candidate| candidate.join("docker-compose.yml").exists());
        if let Some(source) = source {
            fs::create_dir_all(self.paths.index_root())?;
            for name in [
                "docker-compose.yml",
                "Dockerfile.api",
                ".dockerignore",
                "schema",
                "src",
                "config",
                "db",
            ] {
                let from = source.join(name);
                let to = self.paths.index_root().join(name);
                if from.exists() && !to.exists() {
                    copy_entry_recursive(&from, &to)?;
                }
            }
            let old_client = self.environment.home_directory.join(".ultracontext/env");
            if old_client.exists() && !self.paths.client_env().exists() {
                if let Some(parent) = self.paths.client_env().parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::copy(&old_client, self.paths.client_env())?;
            }
            self.rewrite_compose_volumes()?;
            self.ensure_env_files()?;
            self.append_log(&format!(
                "Migrated UltraContext files into {}.",
                self.paths.home.to_string_lossy()
            ))?;
            return Ok(());
        }
        self.download_stack()?;
        self.write_compose_template()?;
        self.write_schema_from_source()?;
        self.ensure_env_files()?;
        self.append_log(&format!(
            "Installed UltraContext runtime into {}.",
            self.paths.home.to_string_lossy()
        ))?;
        Ok(())
    }

    fn download_stack(&mut self) -> CoreResult<()> {
        self.last_health = IndexHealth::new(
            IndexStatus::Starting,
            "install",
            "Downloading UltraContext.",
        );
        let (code, bytes) = self.http.get(ULTRACONTEXT_STACK_URL, "")?;
        if !(200..300).contains(&code) || bytes.is_empty() {
            return Err(CoreError::msg("Could not download UltraContext."));
        }
        let index_root = self.paths.index_root();
        fs::create_dir_all(&index_root)?;
        let staging = index_root.join(format!(
            ".ultracontext-staging-{}",
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&staging)?;
        let unpack_result = (|| -> Result<(), String> {
            let decoder = flate2::read::GzDecoder::new(bytes.as_slice());
            let mut archive = tar::Archive::new(decoder);
            archive
                .unpack(&staging)
                .map_err(|error| error.to_string())?;
            let mut directories = Vec::new();
            for entry in fs::read_dir(&staging).map_err(|error| error.to_string())? {
                let entry = entry.map_err(|error| error.to_string())?;
                if entry.path().is_dir() {
                    directories.push(entry.path());
                }
            }
            if directories.len() != 1 {
                return Err("unexpected archive layout".to_string());
            }
            let source = self.paths.source_directory();
            if source.exists() {
                fs::remove_dir_all(&source).map_err(|error| error.to_string())?;
            }
            fs::rename(&directories[0], &source).map_err(|error| error.to_string())?;
            Ok(())
        })();
        let _ = fs::remove_dir_all(&staging);
        unpack_result.map_err(|_| CoreError::msg("UltraContext download could not be extracted."))?;
        let source = self.paths.source_directory();
        fs::write(source.join("Dockerfile.api"), ULTRACONTEXT_DOCKERFILE)?;
        fs::write(source.join(".dockerignore"), ULTRACONTEXT_DOCKERIGNORE)?;
        Ok(())
    }

    fn write_schema_from_source(&self) -> CoreResult<()> {
        let source_schema = self.paths.source_directory().join("apps/postgres/init.sql");
        if !source_schema.is_file() {
            return Err(CoreError::msg("UltraContext schema is missing from the download."));
        }
        if let Some(parent) = self.paths.schema_file().parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(&source_schema, self.paths.schema_file())?;
        Ok(())
    }

    fn write_compose_template(&self) -> CoreResult<()> {
        let database = self
            .paths
            .database_directory()
            .to_string_lossy()
            .to_string();
        let schema = self.paths.schema_file().to_string_lossy().to_string();
        let text = ULTRACONTEXT_COMPOSE_TEMPLATE
            .replace("__DB__", &database)
            .replace("__SCHEMA__", &schema);
        atomic_write(&self.paths.compose_file(), text.as_bytes())?;
        let link = self.paths.index_root().join(".env");
        if !link.exists() && self.paths.config_env().exists() {
            make_symlink(&self.paths.config_env(), &link)?;
        }
        Ok(())
    }

    fn rewrite_compose_volumes(&self) -> CoreResult<()> {
        let Ok(text) = fs::read_to_string(self.paths.compose_file()) else {
            return Ok(());
        };
        let database = self
            .paths
            .database_directory()
            .to_string_lossy()
            .to_string();
        let schema = self
            .paths
            .index_root()
            .join("schema/init.sql")
            .to_string_lossy()
            .to_string();
        let mut rewritten = text.replace("${HOME}/.agents/ultracontext/db", &database);
        rewritten = rewritten.replace("${HOME}/.ultracontext/db", &database);
        rewritten = rewritten.replace(
            "${HOME}/.agents/ultracontext/schema/init.sql",
            &schema,
        );
        rewritten = rewritten.replace("${HOME}/.ultracontext/schema/init.sql", &schema);
        atomic_write(&self.paths.compose_file(), rewritten.as_bytes())?;
        let link = self.paths.index_root().join(".env");
        if !link.exists() && self.paths.config_env().exists() {
            make_symlink(&self.paths.config_env(), &link)?;
        }
        Ok(())
    }

    fn ensure_env_files(&self) -> CoreResult<()> {
        let config_path = self.paths.config_env();
        let client_path = self.paths.client_env();
        let config_exists = config_path.exists();
        let client_exists = client_path.exists();
        if config_exists && client_exists {
            return Ok(());
        }
        if let Some(parent) = config_path.parent() {
            fs::create_dir_all(parent)?;
        }
        if let Some(parent) = client_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut config = if config_exists {
            env_map(&config_path)
        } else {
            BTreeMap::new()
        };
        let client = if client_exists {
            env_map(&client_path)
        } else {
            BTreeMap::new()
        };
        let fresh = !config_exists && !client_exists;
        let base_url = client
            .get("ULTRACONTEXT_BASE_URL")
            .or_else(|| config.get("ULTRACONTEXT_BASE_URL"))
            .cloned()
            .unwrap_or_else(|| "http://127.0.0.1:18787".to_string());
        let existing_key = client
            .get("ULTRACONTEXT_API_KEY")
            .filter(|value| !value.is_empty())
            .or_else(|| config.get("ULTRACONTEXT_API_KEY").filter(|value| !value.is_empty()))
            .cloned();
        let existing_admin = config
            .get("ULTRACONTEXT_ADMIN_KEY")
            .filter(|value| !value.is_empty())
            .cloned();
        if !config_exists {
            if fresh || (config.is_empty() && existing_key.is_none()) {
                let password = random_hex(32);
                let admin = existing_admin.unwrap_or_else(|| random_hex(64));
                config.insert("POSTGRES_IMAGE".into(), "postgres:17-alpine".into());
                config.insert("POSTGRES_USER".into(), "ultracontext".into());
                config.insert("POSTGRES_PASSWORD".into(), password.clone());
                config.insert("POSTGRES_DB".into(), "ultracontext".into());
                config.insert("POSTGRES_PORT".into(), "5433".into());
                config.insert("API_PORT".into(), "18787".into());
                config.insert("DATABASE_PROVIDER".into(), "postgres".into());
                config.insert(
                    "DATABASE_URL".into(),
                    format!("postgresql://ultracontext:{password}@postgres:5432/ultracontext"),
                );
                config.insert("ULTRACONTEXT_ADMIN_KEY".into(), admin);
                config.insert(
                    "HOST_DATABASE_URL".into(),
                    format!("postgresql://ultracontext:{password}@127.0.0.1:5433/ultracontext"),
                );
                config.insert(
                    "ULTRACONTEXT_API_KEY".into(),
                    existing_key.clone().unwrap_or_default(),
                );
                config.insert("ULTRACONTEXT_BASE_URL".into(), base_url.clone());
                write_env_map(&config_path, &config)?;
            } else {
                write_env_map(&config_path, &config)?;
            }
        }
        if !client_exists {
            let mut derived = BTreeMap::new();
            derived.insert("ULTRACONTEXT_BASE_URL".into(), base_url);
            let key = client
                .get("ULTRACONTEXT_API_KEY")
                .cloned()
                .or_else(|| config.get("ULTRACONTEXT_API_KEY").cloned())
                .unwrap_or_default();
            derived.insert("ULTRACONTEXT_API_KEY".into(), key);
            derived.insert("DAEMON_BOOTSTRAP_MODE".into(), "all".into());
            derived.insert("CLAUDE_INCLUDE_SUBAGENTS".into(), "true".into());
            write_env_map(&client_path, &derived)?;
        }
        if fresh {
            atomic_write(&self.paths.api_key_pending_marker(), b"pending")?;
        }
        let link = self.paths.index_root().join(".env");
        if !link.exists() && config_path.exists() {
            make_symlink(&config_path, &link)?;
        }
        Ok(())
    }

    fn ensure_cli(&mut self) -> CoreResult<()> {
        if self.paths.cli_sync_entry().exists() {
            return Ok(());
        }
        if let Ok(secrets) = IndexSecrets::load(&self.paths) {
            if secrets.daemon_path.as_deref().is_some_and(|path| !path.trim().is_empty()) {
                return Ok(());
            }
        }
        self.last_health = IndexHealth::new(
            IndexStatus::Starting,
            "cli",
            "Installing the UltraContext CLI.",
        );
        fs::create_dir_all(self.paths.cli_directory())?;
        let Some(node) = find_node_executable(&self.environment) else {
            return Err(CoreError::msg(
                "Node.js 22 is required to run UltraContext.",
            ));
        };
        let Some(npm) = find_npm_executable(&self.environment, Some(&node)) else {
            return Err(CoreError::msg(
                "npm is required to install the UltraContext CLI.",
            ));
        };
        let arguments = vec![
            "install".to_string(),
            "--prefix".to_string(),
            self.paths.cli_directory().to_string_lossy().to_string(),
            "--ignore-scripts".to_string(),
            "--no-audit".to_string(),
            "--no-fund".to_string(),
            format!("ultracontext@{ULTRACONTEXT_CLI_VERSION}"),
        ];
        let result = self.processes.run(
            &npm,
            &arguments,
            Some(&self.base_environment()),
            Some(&self.paths.cli_directory()),
        )?;
        if result.exit_code != 0
            || result.timed_out
            || !self.paths.cli_sync_entry().exists()
        {
            return Err(CoreError::msg("UltraContext CLI could not be installed."));
        }
        self.append_log(&format!(
            "Installed UltraContext CLI {}.",
            ULTRACONTEXT_CLI_VERSION
        ))?;
        Ok(())
    }

    fn provision_api_key(&mut self) -> CoreResult<()> {
        self.last_health = IndexHealth::new(
            IndexStatus::Starting,
            "key",
            "Provisioning the UltraContext API key.",
        );
        let mut config = env_map(&self.paths.config_env());
        let mut client = env_map(&self.paths.client_env());
        let base_url = client
            .get("ULTRACONTEXT_BASE_URL")
            .or_else(|| config.get("ULTRACONTEXT_BASE_URL"))
            .cloned()
            .unwrap_or_else(|| "http://127.0.0.1:18787".to_string());
        let admin = config
            .get("ULTRACONTEXT_ADMIN_KEY")
            .cloned()
            .unwrap_or_default();
        if admin.is_empty() {
            return Err(CoreError::msg("UltraContext admin key is missing."));
        }
        let body = serde_json::to_vec(&serde_json::json!({"name": "berth"}))?;
        let url = join_url(&base_url, "v1/keys");
        let (code, response) = self.http.post(&url, &admin, &body)?;
        if !(200..300).contains(&code) {
            return Err(CoreError::msg("UltraContext API key could not be created."));
        }
        let key = serde_json::from_slice::<serde_json::Value>(&response)
            .ok()
            .and_then(|value| value.get("key").and_then(|key| key.as_str()).map(str::to_string))
            .filter(|key| !key.is_empty())
            .ok_or_else(|| CoreError::msg("UltraContext API key could not be created."))?;
        config.insert("ULTRACONTEXT_API_KEY".into(), key.clone());
        write_env_map(&self.paths.config_env(), &config)?;
        client.insert("ULTRACONTEXT_API_KEY".into(), key);
        write_env_map(&self.paths.client_env(), &client)?;
        let marker = self.paths.api_key_pending_marker();
        if marker.exists() {
            let _ = fs::remove_file(marker);
        }
        self.append_log("Provisioned the UltraContext API key.")?;
        Ok(())
    }

    fn verify_mcp(&mut self) -> CoreResult<()> {
        self.last_health = IndexHealth::new(
            IndexStatus::Starting,
            "mcp",
            "Checking the UltraContext MCP endpoint.",
        );
        let secrets = IndexSecrets::load(&self.paths)?;
        let url = join_url(&secrets.base_url, "mcp");
        match self.http.get(&url, &secrets.api_key) {
            Ok((code, _)) if code > 0 => Ok(()),
            Ok(_) => Err(CoreError::msg(
                "UltraContext MCP endpoint did not respond.",
            )),
            Err(error) => Err(CoreError::msg(format!(
                "UltraContext MCP endpoint is unreachable: {error}"
            ))),
        }
    }

    fn append_log(&self, line: &str) -> CoreResult<()> {
        let path = self.paths.runtime_log();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
        writeln!(file, "{line}")?;
        Ok(())
    }

    fn ensure_engine(&mut self) -> CoreResult<()> {
        self.last_health = IndexHealth::new(
            IndexStatus::Starting,
            "engine",
            "Checking the container engine.",
        );
        let kiri_directories = [self.environment.home_directory.join(".kiri/bin")];
        if let Some(docker) = find_executable("docker", &self.environment, &kiri_directories) {
            let arguments = vec!["info".to_string()];
            let environment = self.docker_environment();
            let info = self
                .processes
                .run(&docker, &arguments, Some(&environment), None)?;
            if info.exit_code == 0 {
                return Ok(());
            }
        }
        if let Some(kiri) = find_executable("kiri", &self.environment, &kiri_directories) {
            let arguments = vec!["engine".to_string(), "start".to_string()];
            let environment = self.docker_environment();
            let started = self
                .processes
                .run(&kiri, &arguments, Some(&environment), None)?;
            if started.exit_code != 0 {
                return Err(CoreError::msg("The container engine could not be started."));
            }
            return Ok(());
        }
        Err(CoreError::msg("Docker is not available."))
    }

    fn compose_up(&mut self) -> CoreResult<()> {
        self.last_health = IndexHealth::new(
            IndexStatus::Starting,
            "compose",
            "Starting Postgres and the UltraContext API.",
        );
        let arguments = vec!["up".to_string(), "-d".to_string()];
        let result = self.compose(&arguments)?;
        if result.exit_code != 0 {
            return Err(CoreError::msg("UltraContext containers failed to start."));
        }
        Ok(())
    }

    fn wait_for_api(&mut self) -> CoreResult<()> {
        self.last_health = IndexHealth::new(
            IndexStatus::Starting,
            "health",
            "Waiting for the UltraContext API.",
        );
        let secrets = IndexSecrets::load(&self.paths)?;
        let health_url = join_url(&secrets.base_url, "health");
        let attempts = self.health_poll_attempts;
        let interval = self.health_poll_interval;
        for attempt in 0..attempts {
            if let Ok((code, _)) = self.http.get(&health_url, &secrets.api_key) {
                if (200..300).contains(&code) {
                    return Ok(());
                }
            }
            if let Ok((code, _)) = self.http.get(&secrets.base_url, &secrets.api_key) {
                if code > 0 {
                    return Ok(());
                }
            }
            if attempt + 1 < attempts && !interval.is_zero() {
                std::thread::sleep(interval);
            }
        }
        Err(CoreError::msg("UltraContext API did not become healthy."))
    }

    fn start_daemon(&mut self) -> CoreResult<()> {
        self.last_health = IndexHealth::new(
            IndexStatus::Starting,
            "daemon",
            "Starting the UltraContext daemon.",
        );
        let already_running = self
            .daemon
            .as_mut()
            .map(|child| child.is_running())
            .unwrap_or(false);
        if already_running || self.external_daemon_pid().is_some() {
            return Ok(());
        }
        self.daemon = None;

        let configured = match IndexSecrets::load(&self.paths) {
            Ok(secrets) => secrets
                .daemon_path
                .filter(|path| !path.trim().is_empty())
                .map(PathBuf::from),
            Err(_) => None,
        };
        let (executable, arguments) = if let Some(executable) = configured {
            (executable, vec!["daemon".to_string()])
        } else {
            let Some(node) = find_node_executable(&self.environment) else {
                return Err(CoreError::msg(
                    "Node.js 22 is required to run UltraContext.",
                ));
            };
            let entry = self.paths.cli_sync_entry();
            if !entry.exists() {
                return Err(CoreError::msg("UltraContext CLI is not installed."));
            }
            (
                node,
                vec![entry.to_string_lossy().to_string(), "--daemon".to_string()],
            )
        };
        let _ = fs::create_dir_all(self.environment.home_directory.join(".ultracontext"));
        let environment = self.daemon_environment();
        let child = self.processes.spawn_daemon(
            &executable,
            &arguments,
            &environment,
            &self.paths.daemon_log(),
        )?;
        self.daemon = Some(child);
        Ok(())
    }

    fn external_daemon_pid(&self) -> Option<u32> {
        let lock_path = self
            .environment
            .home_directory
            .join(".ultracontext/daemon.lock");
        let text = fs::read_to_string(lock_path).ok()?;
        let value: serde_json::Value = serde_json::from_str(&text).ok()?;
        let pid = value
            .get("pid")
            .and_then(|pid| pid.as_u64())
            .and_then(|pid| u32::try_from(pid).ok())?;
        if pid > 1 && pid_is_alive(pid) {
            Some(pid)
        } else {
            None
        }
    }

    fn daemon_environment(&self) -> BTreeMap<String, String> {
        let mut environment = self.base_environment();
        if let Ok(values) = IndexSecrets::parse_env(&self.paths.client_env()) {
            for (key, value) in values {
                environment.insert(key, value);
            }
        }
        if let Ok(secrets) = IndexSecrets::load(&self.paths) {
            environment.insert("ULTRACONTEXT_BASE_URL".to_string(), secrets.base_url);
            if !secrets.api_key.is_empty() {
                environment.insert("ULTRACONTEXT_API_KEY".to_string(), secrets.api_key);
            }
        }
        environment
            .entry("DAEMON_BOOTSTRAP_MODE".to_string())
            .or_insert_with(|| "all".to_string());
        environment
            .entry("CLAUDE_INCLUDE_SUBAGENTS".to_string())
            .or_insert_with(|| "true".to_string());
        environment
    }

    fn base_environment(&self) -> BTreeMap<String, String> {
        let mut environment: BTreeMap<String, String> = std::env::vars().collect();
        for (key, value) in &self.environment.variables {
            environment.insert(key.clone(), value.clone());
        }
        environment
    }

    fn compose(&self, arguments: &[String]) -> CoreResult<ProcessResult> {
        let kiri_directories = [self.environment.home_directory.join(".kiri/bin")];
        let compose = find_executable("docker-compose", &self.environment, &kiri_directories)
            .or_else(|| find_executable("docker", &self.environment, &kiri_directories));
        let Some(compose) = compose else {
            return Err(CoreError::msg("docker-compose is not available."));
        };
        let mut args: Vec<String> = Vec::new();
        if compose
            .file_name()
            .map(|name| name.to_string_lossy() == "docker")
            .unwrap_or(false)
        {
            args.push("compose".to_string());
        }
        let index_root = self.paths.index_root();
        args.push("--project-directory".to_string());
        args.push(index_root.to_string_lossy().to_string());
        args.push("-f".to_string());
        args.push(self.paths.compose_file().to_string_lossy().to_string());
        args.extend_from_slice(arguments);
        let environment = self.docker_environment();
        self.processes
            .run(&compose, &args, Some(&environment), Some(&index_root))
    }

    fn docker_environment(&self) -> BTreeMap<String, String> {
        let mut environment = self.base_environment();
        let socket = self
            .environment
            .home_directory
            .join(".kiri/run/docker.sock");
        if socket.exists() {
            environment.insert(
                "DOCKER_HOST".to_string(),
                format!("unix://{}", socket.to_string_lossy()),
            );
        }
        environment
    }
}

const ULTRACONTEXT_COMPOSE_TEMPLATE: &str = r#"name: ultracontext

services:
  postgres:
    image: ${POSTGRES_IMAGE:-postgres:17-alpine}
    restart: unless-stopped
    ports:
      - "${POSTGRES_PORT:-5433}:5432"
    environment:
      POSTGRES_USER: ${POSTGRES_USER:-ultracontext}
      POSTGRES_PASSWORD: ${POSTGRES_PASSWORD}
      POSTGRES_DB: ${POSTGRES_DB:-ultracontext}
    healthcheck:
      test: ["CMD-SHELL", "pg_isready -U ${POSTGRES_USER:-ultracontext} -d ${POSTGRES_DB:-ultracontext}"]
      interval: 5s
      timeout: 5s
      retries: 20
    volumes:
      - __DB__:/var/lib/postgresql/data
      - __SCHEMA__:/docker-entrypoint-initdb.d/01-init.sql:ro

  api:
    build:
      context: ./src
      dockerfile: Dockerfile.api
    restart: unless-stopped
    ports:
      - "${API_PORT:-18787}:8787"
    environment:
      DATABASE_PROVIDER: postgres
      DATABASE_URL: postgresql://${POSTGRES_USER:-ultracontext}:${POSTGRES_PASSWORD}@postgres:5432/${POSTGRES_DB:-ultracontext}
      ULTRACONTEXT_ADMIN_KEY: ${ULTRACONTEXT_ADMIN_KEY}
      PORT: "8787"
    depends_on:
      postgres:
        condition: service_healthy

volumes: {}
"#;

fn env_map(path: &Path) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    if let Ok(values) = IndexSecrets::parse_env(path) {
        for (key, value) in values {
            map.insert(key, value);
        }
    }
    map
}

fn write_env_map(path: &Path, map: &BTreeMap<String, String>) -> CoreResult<()> {
    let mut text = String::new();
    for (key, value) in map {
        text.push_str(key);
        text.push('=');
        text.push_str(value);
        text.push('\n');
    }
    atomic_write(path, text.as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

fn random_hex(bytes: usize) -> String {
    let mut out = String::with_capacity(bytes * 2);
    while out.len() < bytes * 2 {
        out.push_str(&uuid::Uuid::new_v4().simple().to_string());
    }
    out.truncate(bytes * 2);
    out
}

fn pid_is_alive(pid: u32) -> bool {
    Command::new("/bin/kill")
        .args(["-0", &pid.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

fn nvm_bin_directories(environment: &HostEnvironment) -> Vec<PathBuf> {
    let mut directories = Vec::new();
    let root = environment.home_directory.join(".nvm/versions/node");
    if let Ok(entries) = fs::read_dir(root) {
        let mut versions: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path().join("bin"))
            .filter(|path| path.is_dir())
            .collect();
        versions.sort();
        versions.reverse();
        directories.extend(versions);
    }
    directories.push(environment.home_directory.join(".volta/bin"));
    directories.push(environment.home_directory.join(".bun/bin"));
    directories
}

fn find_node_executable(environment: &HostEnvironment) -> Option<PathBuf> {
    let extra = nvm_bin_directories(environment);
    find_executable("node", environment, &extra)
}

fn find_npm_executable(environment: &HostEnvironment, node: Option<&Path>) -> Option<PathBuf> {
    if let Some(node) = node {
        if let Some(parent) = node.parent() {
            let sibling = parent.join("npm");
            if is_executable_file(&sibling) {
                return Some(sibling);
            }
        }
    }
    let extra = nvm_bin_directories(environment);
    find_executable("npm", environment, &extra)
}

// MARK: - SessionIngest

/// Publishes local sessions into UltraContext. Existing contexts are never rewritten.
pub struct SessionIngest {
    environment: HostEnvironment,
    paths: IndexPaths,
    http: Arc<dyn IndexHTTPClient>,
    registry: Arc<AgentRegistry>,
}

impl SessionIngest {
    pub fn new(
        environment: HostEnvironment,
        paths: IndexPaths,
        http: Arc<dyn IndexHTTPClient>,
        registry: Arc<AgentRegistry>,
    ) -> Self {
        Self {
            environment,
            paths,
            http,
            registry,
        }
    }

    pub fn with_live_http(
        environment: HostEnvironment,
        paths: IndexPaths,
        registry: Arc<AgentRegistry>,
    ) -> Self {
        Self::new(
            environment,
            paths,
            Arc::new(LiveIndexHTTPClient::new()),
            registry,
        )
    }

    pub fn paths(&self) -> &IndexPaths {
        &self.paths
    }

    pub fn ingest_new_sessions(&self) -> CoreResult<BTreeMap<String, usize>> {
        if !self.paths.requires_runtime()
            || self.environment.variables.contains_key("BERTH_HOME")
        {
            return Ok(BTreeMap::new());
        }
        let secrets = IndexSecrets::load(&self.paths)?;
        let mut state = load_ingest_state(&self.paths.ingest_state());
        let mut changed = false;
        let mut first_error: Option<CoreError> = None;
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for adapter in self.registry.all() {
            let installation = adapter.discover(&self.environment, &PathOverrides::default());
            if !installation.status.is_available() {
                continue;
            }
            let outcome = adapter.scan(&self.environment, &installation, &[], None)?;
            let mut published = 0usize;
            for session in &outcome.sessions {
                let key = format!("{}:{}", session.agent.raw(), session.original_id);
                if let Some(entry) = state.get(&key) {
                    let Some(previous_count) = entry.message_count else {
                        if let Some(entry) = state.get_mut(&key) {
                            entry.message_count = Some(session.message_count);
                            entry.updated_at = session.updated_at;
                        }
                        save_ingest_state(&self.paths.ingest_state(), &state)?;
                        changed = false;
                        continue;
                    };
                    if session.message_count <= previous_count {
                        continue;
                    }
                    let result = (|| -> CoreResult<Option<usize>> {
                        let messages = load_all_messages(adapter.as_ref(), session)?;
                        let previous = previous_count.min(messages.len());
                        if messages.len() > previous {
                            let context_id = entry.context_id.clone();
                            self.append_messages(
                                &secrets,
                                &context_id,
                                session,
                                &messages[previous..],
                            )?;
                            Ok(Some(messages.len()))
                        } else {
                            Ok(None)
                        }
                    })();
                    match result {
                        Ok(Some(count)) => {
                            if let Some(entry) = state.get_mut(&key) {
                                entry.message_count = Some(count);
                                entry.updated_at = session.updated_at;
                            }
                            save_ingest_state(&self.paths.ingest_state(), &state)?;
                            changed = false;
                            published += 1;
                        }
                        Ok(None) => {
                            if let Some(entry) = state.get_mut(&key) {
                                entry.message_count = Some(session.message_count);
                            }
                            save_ingest_state(&self.paths.ingest_state(), &state)?;
                            changed = false;
                        }
                        Err(error) => {
                            self.record_error(&format!(
                                "Could not update session {}: {error}",
                                session.title
                            ));
                            if first_error.is_none() {
                                first_error = Some(error);
                            }
                        }
                    }
                    continue;
                }
                let messages = match load_all_messages(adapter.as_ref(), session) {
                    Ok(messages) => messages,
                    Err(error) => {
                        self.record_error(&format!(
                            "Could not read session {}: {error}",
                            session.title
                        ));
                        if first_error.is_none() {
                            first_error = Some(error);
                        }
                        continue;
                    }
                };
                let context_id = match self.create_context(&secrets, session) {
                    Ok(context_id) => context_id,
                    Err(error) => {
                        self.record_error(&format!(
                            "Could not create context for {}: {error}",
                            session.title
                        ));
                        if first_error.is_none() {
                            first_error = Some(error);
                        }
                        continue;
                    }
                };
                // Persist the context id before appending so a failed batch can resume without
                // creating a duplicate context on the next scan.
                state.insert(
                    key.clone(),
                    IngestEntry {
                        context_id: context_id.clone(),
                        message_count: Some(0),
                        updated_at: session.updated_at,
                    },
                );
                save_ingest_state(&self.paths.ingest_state(), &state)?;
                match self.append_messages(&secrets, &context_id, session, &messages) {
                    Ok(()) => {
                        if let Some(entry) = state.get_mut(&key) {
                            entry.message_count = Some(messages.len());
                            entry.updated_at = session.updated_at;
                        }
                        save_ingest_state(&self.paths.ingest_state(), &state)?;
                        published += 1;
                    }
                    Err(error) => {
                        self.record_error(&format!(
                            "Could not publish messages for {}: {error}",
                            session.title
                        ));
                        if first_error.is_none() {
                            first_error = Some(error);
                        }
                    }
                }
            }
            counts.insert(adapter.kind().raw().to_string(), published);
        }
        if changed {
            save_ingest_state(&self.paths.ingest_state(), &state)?;
        }
        if let Some(error) = first_error {
            return Err(error);
        }
        Ok(counts)
    }

    pub fn publish(&self, session: &SessionSummary, messages: &[Message]) -> CoreResult<String> {
        let secrets = IndexSecrets::load(&self.paths)?;
        let mut state = load_ingest_state(&self.paths.ingest_state());
        let key = format!("{}:{}", session.agent.raw(), session.original_id);
        if let Some(existing) = state.get(&key) {
            return Ok(existing.context_id.clone());
        }
        let context_id = self.create_context(&secrets, session)?;
        self.append_messages(&secrets, &context_id, session, messages)?;
        state.insert(
            key,
            IngestEntry {
                context_id: context_id.clone(),
                message_count: Some(messages.len()),
                updated_at: session.updated_at,
            },
        );
        save_ingest_state(&self.paths.ingest_state(), &state)?;
        Ok(context_id)
    }

    fn post_with_retry(
        &self,
        url: &str,
        api_key: &str,
        body: &[u8],
    ) -> CoreResult<(u16, Vec<u8>)> {
        let mut attempt = 0usize;
        loop {
            attempt += 1;
            match self.http.post(url, api_key, body) {
                Ok((code, _response)) if code >= 500 && attempt < 3 => {
                    std::thread::sleep(Duration::from_millis(120 * attempt as u64));
                }
                Ok(result) => return Ok(result),
                Err(_) if attempt < 3 => {
                    std::thread::sleep(Duration::from_millis(120 * attempt as u64));
                }
                Err(error) => return Err(error),
            }
        }
    }

    pub fn record_error(&self, message: &str) {
        let path = self.paths.ingest_log();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(file, "{}", redact(message));
        }
    }

    fn create_context(
        &self,
        secrets: &IndexSecrets,
        session: &SessionSummary,
    ) -> CoreResult<String> {
        let body = session_metadata(session);
        let mut payload = serde_json::Map::new();
        payload.insert("metadata".to_string(), body);
        let bytes = serde_json::to_vec(&serde_json::Value::Object(payload))?;
        let url = join_url(&secrets.base_url, "contexts");
        let (code, response) = self.post_with_retry(&url, &secrets.api_key, &bytes)?;
        if !(200..300).contains(&code) {
            return Err(CoreError::msg("UltraContext rejected a new context."));
        }
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(&response) else {
            return Err(CoreError::msg("UltraContext rejected a new context."));
        };
        let id = value
            .get("id")
            .and_then(|id| id.as_str())
            .map(str::to_string);
        id.ok_or_else(|| CoreError::msg("UltraContext rejected a new context."))
    }

    fn append_messages(
        &self,
        secrets: &IndexSecrets,
        context_id: &str,
        session: &SessionSummary,
        messages: &[Message],
    ) -> CoreResult<()> {
        let metadata = session_metadata(session);
        let mut payloads: Vec<serde_json::Value> = Vec::new();
        for message in messages {
            let mut parts: Vec<&str> = Vec::new();
            for part in &message.content_parts {
                match part {
                    ContentPart::Text { text } | ContentPart::Reasoning { text } => {
                        parts.push(text.as_str());
                    }
                    ContentPart::ToolCall { call } => parts.push(call.name.as_str()),
                    ContentPart::ToolResult { result } => parts.push(result.output.as_str()),
                    ContentPart::FileReference { file } => parts.push(file.path.as_str()),
                    ContentPart::Unknown { .. } => {}
                }
            }
            let text = parts.join("\n");
            if text.is_empty() {
                continue;
            }
            let role = role_raw(message.role);
            let timestamp = match &message.timestamp {
                Some(timestamp) => timestamp.to_rfc3339_opts(SecondsFormat::Secs, true),
                None => Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true),
            };
            let message_text: String = text
                .chars()
                .filter(|character| *character != '\0')
                .take(8_000)
                .collect();
            let mut content = serde_json::Map::new();
            content.insert(
                "message".to_string(),
                serde_json::Value::String(message_text),
            );
            content.insert(
                "event_type".to_string(),
                serde_json::Value::String(role.to_string()),
            );
            content.insert(
                "timestamp".to_string(),
                serde_json::Value::String(timestamp),
            );
            let mut object = serde_json::Map::new();
            object.insert(
                "role".to_string(),
                serde_json::Value::String(role.to_string()),
            );
            object.insert("content".to_string(), serde_json::Value::Object(content));
            object.insert("metadata".to_string(), metadata.clone());
            payloads.push(serde_json::Value::Object(object));
        }
        if payloads.is_empty() {
            return Ok(());
        }
        let url = join_url(&secrets.base_url, &format!("contexts/{context_id}"));
        let mut index = 0usize;
        while index < payloads.len() {
            let end = (index + 15).min(payloads.len());
            let body = serde_json::to_vec(&payloads[index..end])?;
            let (code, _) = self.post_with_retry(&url, &secrets.api_key, &body)?;
            if !(200..300).contains(&code) {
                return Err(CoreError::msg("UltraContext rejected a message batch."));
            }
            index = end;
        }
        Ok(())
    }
}

fn role_raw(role: MessageRole) -> &'static str {
    match role {
        MessageRole::User => "user",
        MessageRole::Assistant => "assistant",
        MessageRole::System => "system",
        MessageRole::Tool => "tool",
        MessageRole::Unknown => "unknown",
    }
}

fn session_metadata(session: &SessionSummary) -> serde_json::Value {
    let clean = |value: &str| value.replace('\0', "");
    let mut metadata = serde_json::Map::new();
    metadata.insert(
        "source".to_string(),
        serde_json::Value::String(session.agent.raw().to_string()),
    );
    metadata.insert(
        "session_id".to_string(),
        serde_json::Value::String(clean(&session.original_id)),
    );
    metadata.insert(
        "project_path".to_string(),
        serde_json::Value::String(clean(&session.project_path)),
    );
    metadata.insert(
        "berth_origin".to_string(),
        serde_json::Value::String(clean(&session.id)),
    );
    serde_json::Value::Object(metadata)
}

fn load_all_messages(
    adapter: &dyn AgentAdapter,
    session: &SessionSummary,
) -> CoreResult<Vec<Message>> {
    let mut messages = Vec::new();
    let mut offset = 0usize;
    loop {
        let page = adapter.page(session, offset, 500)?;
        messages.extend(page.messages);
        match page.next_offset {
            Some(next) if next > offset => offset = next,
            _ => break,
        }
    }
    Ok(messages)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IngestEntry {
    context_id: String,
    #[serde(default)]
    message_count: Option<usize>,
    #[serde(default)]
    updated_at: Option<DateTime<Utc>>,
}

fn load_ingest_state(path: &Path) -> BTreeMap<String, IngestEntry> {
    let Ok(data) = fs::read(path) else {
        return BTreeMap::new();
    };
    if let Ok(state) = serde_json::from_slice::<BTreeMap<String, IngestEntry>>(&data) {
        return state;
    }
    serde_json::from_slice::<BTreeMap<String, String>>(&data)
        .unwrap_or_default()
        .into_iter()
        .map(|(key, context_id)| {
            (
                key,
                IngestEntry {
                    context_id,
                    message_count: None,
                    updated_at: None,
                },
            )
        })
        .collect()
}

fn save_ingest_state(path: &Path, state: &BTreeMap<String, IngestEntry>) -> CoreResult<()> {
    let json = serde_json::to_vec_pretty(state)?;
    atomic_write(path, &json)
}
