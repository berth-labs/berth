use crate::util::expand_tilde;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostEnvironment {
    pub home_directory: PathBuf,
    pub variables: BTreeMap<String, String>,
}

impl HostEnvironment {
    pub fn new(home_directory: PathBuf, variables: BTreeMap<String, String>) -> Self {
        Self { home_directory, variables }
    }

    /// Real host unless BERTH_HOME points elsewhere; in isolated mode data-location
    /// variables are dropped too so nothing from the real machine is read.
    pub fn current() -> Self {
        let variables: BTreeMap<String, String> = std::env::vars().collect();
        if let Some(override_home) = variables.get("BERTH_HOME").filter(|v| !v.is_empty()) {
            let mut cleaned = variables.clone();
            for name in [
                "CLAUDE_CONFIG_DIR",
                "CLAUDE_CODE_HOME",
                "OPENCODE_DATA_HOME",
                "XDG_DATA_HOME",
                "XDG_CONFIG_HOME",
                "CODEX_HOME",
                "CODEX_SQLITE_HOME",
                "ZCODE_HOME",
                "ZCODE_DB",
                "GEMINI_HOME",
            ] {
                cleaned.remove(name);
            }
            let expanded = if let Some(rest) = override_home.strip_prefix("~/") {
                dirs_home().join(rest)
            } else if override_home == "~" {
                dirs_home()
            } else {
                PathBuf::from(override_home)
            };
            return Self::new(expanded, cleaned);
        }
        Self::new(dirs_home(), variables)
    }

    pub fn isolated(home: impl Into<PathBuf>) -> Self {
        Self::new(home.into(), BTreeMap::new())
    }

    pub fn directory_for_variable(&self, name: &str) -> Option<PathBuf> {
        let value = self.variables.get(name)?.trim();
        if value.is_empty() {
            return None;
        }
        Some(expand_tilde(value, &self.home_directory))
    }

    pub fn variable(&self, name: &str) -> Option<&str> {
        self.variables.get(name).map(|s| s.as_str())
    }

    pub fn expand_tilde(&self, path: &str) -> PathBuf {
        expand_tilde(path, &self.home_directory)
    }

    pub fn home_path(&self, relative: &str) -> PathBuf {
        self.home_directory.join(relative)
    }

    pub fn opencode_config_dir(&self) -> PathBuf {
        if let Some(xdg) = self.directory_for_variable("XDG_CONFIG_HOME") {
            let candidate = xdg.join("opencode");
            if candidate.is_dir() {
                return candidate;
            }
        }
        self.home_directory.join(".config/opencode")
    }
}

fn dirs_home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    pub root: PathBuf,
}

impl AppPaths {
    pub fn standard(environment: &HostEnvironment) -> Self {
        Self { root: environment.home_directory.join("Library/Application Support/Berth") }
    }

    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn index_database(&self) -> PathBuf {
        self.root.join("berth.sqlite")
    }

    pub fn default_backups(&self) -> PathBuf {
        self.root.join("Backups")
    }

    pub fn backups_dir(&self, custom: Option<&str>, environment: &HostEnvironment) -> PathBuf {
        match custom.map(str::trim).filter(|s| !s.is_empty()) {
            Some(path) => environment.expand_tilde(path),
            None => self.default_backups(),
        }
    }

    pub fn snapshots(&self) -> PathBuf {
        self.root.join("Snapshots")
    }

    pub fn logs(&self) -> PathBuf {
        self.root.join("Logs")
    }

    pub fn ensure_root(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.root)
    }
}

pub fn display_path(path: &Path) -> String {
    path.to_string_lossy().to_string()
}
