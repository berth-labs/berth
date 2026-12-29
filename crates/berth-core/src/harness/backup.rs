use crate::agents::CoreResult;
use chrono::{DateTime, Utc};
use std::fs;
use std::path::{Path, PathBuf};

/// Backups and bounded retention shared by harness config and skill writers.
pub struct HarnessBackup;

impl HarnessBackup {
    pub const RETENTION_LIMIT: usize = 10;

    /// Back up a config file (or directory) with the default retention and current time.
    pub fn backup(path: &Path, hidden: bool) -> CoreResult<Option<PathBuf>> {
        Self::backup_at(path, Utc::now(), Self::RETENTION_LIMIT, hidden)
    }

    pub fn backup_file(path: &Path) -> CoreResult<Option<PathBuf>> {
        Self::backup(path, false)
    }

    pub fn backup_dir(path: &Path) -> CoreResult<Option<PathBuf>> {
        Self::backup(path, true)
    }

    /// Collision-safe backup with an explicit timestamp/retention limit.
    pub fn backup_at(
        path: &Path,
        date: DateTime<Utc>,
        limit: usize,
        hidden: bool,
    ) -> CoreResult<Option<PathBuf>> {
        if fs::symlink_metadata(path).is_err() {
            return Ok(None);
        }
        let Some(parent) = path.parent() else {
            return Ok(None);
        };
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
            return Ok(None);
        };
        let dot = if hidden { "." } else { "" };
        let stamp = date.format("%Y%m%dT%H%M%S-%3f").to_string();
        let prefix = format!("{dot}{file_name}.berth-{stamp}-");

        let mut max_index: u32 = 0;
        if let Ok(entries) = fs::read_dir(parent) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let Some(name) = name.to_str() else { continue };
                if let Some(middle) = name
                    .strip_prefix(&prefix)
                    .and_then(|s| s.strip_suffix(".bak"))
                {
                    if let Ok(value) = middle.parse::<u32>() {
                        max_index = max_index.max(value);
                    }
                }
            }
        }

        let mut index = max_index.saturating_add(1);
        let backup_path = loop {
            let candidate = parent.join(format!("{prefix}{index:04}.bak"));
            if fs::symlink_metadata(&candidate).is_err() {
                break candidate;
            }
            index = index.saturating_add(1);
        };

        copy_item(path, &backup_path)?;
        prune(parent, &format!("{dot}{file_name}.berth-"), limit);
        Ok(Some(backup_path))
    }
}

fn prune(parent: &Path, backup_prefix: &str, limit: usize) {
    if limit == 0 {
        return;
    }
    let Ok(entries) = fs::read_dir(parent) else {
        return;
    };
    let mut backups: Vec<String> = entries
        .flatten()
        .filter_map(|entry| entry.file_name().to_str().map(str::to_string))
        .filter(|name| name.starts_with(backup_prefix) && name.ends_with(".bak"))
        .collect();
    backups.sort();
    if backups.len() <= limit {
        return;
    }
    let remove_count = backups.len() - limit;
    for name in backups.into_iter().take(remove_count) {
        let _ = remove_path(&parent.join(name));
    }
}

pub(crate) fn copy_item(src: &Path, dst: &Path) -> std::io::Result<()> {
    let meta = fs::symlink_metadata(src)?;
    if meta.file_type().is_symlink() {
        let target = fs::read_link(src)?;
        remove_path_if_exists(dst)?;
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(target, dst)?;
        }
        #[cfg(not(unix))]
        {
            let _ = target;
            return Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "symlink copy unsupported",
            ));
        }
        return Ok(());
    }
    if meta.is_dir() {
        fs::create_dir_all(dst)?;
        let mut entries: Vec<PathBuf> = fs::read_dir(src)?
            .flatten()
            .map(|entry| entry.path())
            .collect();
        entries.sort();
        for entry in entries {
            let Some(name) = entry.file_name() else {
                continue;
            };
            copy_item(&entry, &dst.join(name))?;
        }
        return Ok(());
    }
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(src, dst)?;
    Ok(())
}

pub(crate) fn remove_path(path: &Path) -> std::io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.is_dir() && !meta.file_type().is_symlink() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

pub(crate) fn remove_path_if_exists(path: &Path) -> std::io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(_) => remove_path(path),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}
