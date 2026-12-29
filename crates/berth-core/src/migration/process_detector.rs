use crate::environment::HostEnvironment;
use crate::models::AgentKind;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const OUTPUT_LIMIT: usize = 2_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutput {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
}

/// Runs a command directly (never through a shell), capturing bounded stdout/stderr with a timeout.
pub(crate) fn run_command(
    executable: &Path,
    arguments: &[&str],
    timeout: Duration,
) -> std::io::Result<CommandOutput> {
    let mut command = Command::new(executable);
    command
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn()?;

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let stdout_box: Arc<Mutex<Vec<u8>>> = Arc::new(Mutex::new(Vec::new()));
    let stderr_box: Arc<Mutex<Vec<u8>>> = Arc::new(Mutex::new(Vec::new()));

    fn spawn_reader(
        stream: Option<impl Read + Send + 'static>,
        shared: Arc<Mutex<Vec<u8>>>,
    ) -> std::sync::mpsc::Receiver<()> {
        let (sender, receiver) = std::sync::mpsc::channel();
        thread::spawn(move || {
            if let Some(mut stream) = stream {
                let mut buffer = [0u8; 8192];
                loop {
                    match stream.read(&mut buffer) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if let Ok(mut guard) = shared.lock() {
                                let remaining = OUTPUT_LIMIT.saturating_sub(guard.len());
                                if remaining > 0 {
                                    let take = remaining.min(n);
                                    guard.extend_from_slice(&buffer[..take]);
                                }
                            }
                        }
                    }
                }
            }
            let _ = sender.send(());
        });
        receiver
    }

    let stdout_done = spawn_reader(stdout, stdout_box.clone());
    let stderr_done = spawn_reader(stderr, stderr_box.clone());

    let started = Instant::now();
    let mut timed_out = false;
    let status = loop {
        match child.try_wait()? {
            Some(status) => break status,
            None => {
                if started.elapsed() >= timeout {
                    timed_out = true;
                    let _ = child.kill();
                    break child.wait()?;
                }
                thread::sleep(Duration::from_millis(10));
            }
        }
    };

    // Give pipe readers a bounded grace period; a grandchild may keep a pipe open.
    let _ = stdout_done.recv_timeout(Duration::from_millis(1500));
    let _ = stderr_done.recv_timeout(Duration::from_millis(1500));

    let stdout = stdout_box
        .lock()
        .map(|guard| String::from_utf8_lossy(&guard).to_string())
        .unwrap_or_default();
    let stderr = stderr_box
        .lock()
        .map(|guard| String::from_utf8_lossy(&guard).to_string())
        .unwrap_or_default();

    Ok(CommandOutput {
        exit_code: status.code().unwrap_or(-1),
        stdout,
        stderr,
        timed_out,
    })
}

pub(crate) fn find_executable(
    name: &str,
    environment: &HostEnvironment,
    extra_directories: &[PathBuf],
) -> Option<PathBuf> {
    let mut directories: Vec<PathBuf> = extra_directories.to_vec();
    if let Some(path) = environment.variables.get("PATH") {
        directories.extend(
            path.split(':')
                .filter(|entry| !entry.is_empty())
                .map(PathBuf::from),
        );
    }
    directories.push(PathBuf::from("/opt/homebrew/bin"));
    directories.push(PathBuf::from("/usr/local/bin"));
    directories.push(PathBuf::from("/usr/bin"));
    directories.push(PathBuf::from("/bin"));
    directories.push(environment.home_directory.join(".local/bin"));

    for directory in directories {
        if directory.as_os_str().is_empty() {
            continue;
        }
        let candidate = directory.join(name);
        if is_executable(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn is_executable(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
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

/// Detects whether a destination agent is running, so restore can refuse to replace a live store.
pub struct DestinationProcessDetector;

impl DestinationProcessDetector {
    pub fn running_processes(agent: AgentKind) -> Vec<String> {
        if agent == AgentKind::OpenCode {
            return OpenCodeProcessDetector::running_processes();
        }
        let Ok(output) = run_command(
            Path::new("/bin/ps"),
            &["-axww", "-o", "pid=,command="],
            Duration::from_secs(5),
        ) else {
            return Vec::new();
        };
        if output.exit_code != 0 {
            return Vec::new();
        }
        Self::running_processes_from_output(agent, &output.stdout)
    }

    pub fn running_processes_from_output(agent: AgentKind, output: &str) -> Vec<String> {
        match agent {
            AgentKind::OpenCode => OpenCodeProcessDetector::running_processes_from_output(output),
            AgentKind::ClaudeCode => matching(output, &["claude"], &[]),
            AgentKind::Zcode => matching(output, &["zcode"], &["ZCode.app/Contents/MacOS/"]),
            AgentKind::Codex => matching(output, &["codex"], &[]),
            AgentKind::Antigravity => matching(output, &["antigravity"], &["Antigravity"]),
        }
    }
}

pub struct OpenCodeProcessDetector;

impl OpenCodeProcessDetector {
    pub fn running_processes() -> Vec<String> {
        let Ok(output) = run_command(
            Path::new("/bin/ps"),
            &["-axww", "-o", "pid=,command="],
            Duration::from_secs(5),
        ) else {
            return Vec::new();
        };
        if output.exit_code != 0 {
            return Vec::new();
        }
        Self::running_processes_from_output(&output.stdout)
    }

    pub fn running_processes_from_output(output: &str) -> Vec<String> {
        let mut results = Vec::new();
        for line in output.lines() {
            let trimmed = line.trim();
            let Some((pid, command)) = split_pid_command(trimmed) else {
                continue;
            };
            let executable = command.split_whitespace().next().unwrap_or(command);
            if executable.contains("OpenCode.app/Contents/MacOS/OpenCode") {
                results.push(format!("desktop app, pid {pid}"));
            } else if Path::new(executable)
                .file_name()
                .and_then(|name| name.to_str())
                == Some("opencode")
            {
                results.push(format!("CLI or server, pid {pid}"));
            }
        }
        results
    }
}

fn split_pid_command(line: &str) -> Option<(&str, &str)> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let split_at = trimmed.find(char::is_whitespace)?;
    let pid = &trimmed[..split_at];
    let command = trimmed[split_at..].trim_start();
    if pid.is_empty() || command.is_empty() {
        return None;
    }
    Some((pid, command))
}

fn matching(output: &str, names: &[&str], app_bundles: &[&str]) -> Vec<String> {
    let mut results = Vec::new();
    for line in output.lines() {
        let Some((pid, command)) = split_pid_command(line) else {
            continue;
        };
        let executable = command.split_whitespace().next().unwrap_or(command);
        let base = Path::new(executable)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("")
            .to_lowercase();
        if names.iter().any(|name| *name == base)
            || app_bundles.iter().any(|bundle| command.contains(bundle))
        {
            results.push(format!("pid {pid}"));
        }
    }
    results
}
