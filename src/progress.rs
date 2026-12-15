use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub path: String,
    pub index: usize,
    pub total: usize,
    pub wpm: u32,
    pub mtime: u64,
    pub size: u64,
    pub last_opened: u64,
    /// Per-file reader state. Absent in older stores; serde fills defaults.
    #[serde(default = "default_chunk")]
    pub chunk: u32,
    #[serde(default = "default_orp")]
    pub orp: f32,
    #[serde(default)]
    pub chapter: u32,
}

fn default_chunk() -> u32 {
    1
}

fn default_orp() -> f32 {
    0.35
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Store {
    #[serde(default)]
    pub files: HashMap<String, Entry>,
}

impl Store {
    pub fn key(path: &Path) -> String {
        let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        blake3::hash(canonical.to_string_lossy().as_bytes())
            .to_hex()
            .to_string()
    }

    pub fn get(&self, path: &Path) -> Option<&Entry> {
        self.files.get(&Self::key(path))
    }

    pub fn put(&mut self, entry: Entry) {
        self.files.insert(Self::key(Path::new(&entry.path)), entry);
    }

    pub fn recents(&self, limit: usize) -> Vec<&Entry> {
        let mut all: Vec<&Entry> = self.files.values().collect();
        all.sort_by_key(|e| std::cmp::Reverse(e.last_opened));
        all.truncate(limit);
        all
    }
}

/// Most recently opened entry.
pub fn most_recent(store: &Store) -> Option<&Entry> {
    store.files.values().max_by_key(|e| e.last_opened)
}

/// Resolve a path against the current directory so saved entries survive a cwd change.
pub fn absolute(path: &Path) -> PathBuf {
    let resolved = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|dir| dir.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    resolved.canonicalize().unwrap_or(resolved)
}

pub fn store_path() -> PathBuf {
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(dirs::state_dir)
        .or_else(dirs::data_local_dir)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("rsvp-tui/progress.toml")
}

pub fn load() -> Store {
    let path = store_path();
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return Store::default();
    };
    match toml::from_str(&raw) {
        Ok(store) => store,
        Err(err) => {
            eprintln!("warning: {}: {err}; progress reset", path.display());
            Store::default()
        }
    }
}

pub fn save(store: &Store) -> Result<()> {
    let path = store_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).context("create state dir")?;
    }
    let text = toml::to_string_pretty(store).context("serialise progress")?;
    // Unique temp name: concurrent readers must not clobber each other's temp file.
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&tmp, text).context("write progress")?;
    std::fs::rename(&tmp, &path).context("replace progress")?;
    Ok(())
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn file_meta(path: &Path) -> (u64, u64) {
    let Ok(meta) = std::fs::metadata(path) else {
        return (0, 0);
    };
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    (mtime, meta.len())
}

pub fn entry_for(
    path: &Path,
    index: usize,
    total: usize,
    wpm: u32,
    chunk: u32,
    orp: f64,
    chapter: u32,
) -> Entry {
    let path = absolute(path);
    let (mtime, size) = file_meta(&path);
    Entry {
        path: path.to_string_lossy().into_owned(),
        index: index.min(total.saturating_sub(1)),
        total,
        wpm,
        mtime,
        size,
        last_opened: now(),
        chunk,
        orp: orp as f32,
        chapter,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, last_opened: u64) -> Entry {
        Entry {
            path: path.into(),
            index: 0,
            total: 1,
            wpm: 300,
            mtime: 0,
            size: 0,
            last_opened,
            chunk: 1,
            orp: 0.35,
            chapter: 0,
        }
    }

    #[test]
    fn most_recent_uses_last_opened() {
        let mut store = Store::default();
        store.files.insert("old".into(), entry("old.txt", 10));
        store.files.insert("new".into(), entry("new.txt", 20));
        assert_eq!(most_recent(&store).unwrap().path, "new.txt");
    }

    #[test]
    fn entry_path_is_absolute() {
        let entry = entry_for(Path::new("Cargo.toml"), 0, 1, 300, 1, 0.35, 0);
        assert!(Path::new(&entry.path).is_absolute(), "{}", entry.path);
        assert!(entry.path.ends_with("Cargo.toml"), "{}", entry.path);
    }
}
