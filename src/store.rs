//! Everything RSDeck keeps on disk, under `Documents/.rsdeck/<game>`.

use anyhow::{Context, Result};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub fn league_dir() -> Result<PathBuf> {
    let documents = dirs::document_dir().or_else(dirs::home_dir).context("No Documents folder")?;
    let dir = documents.join(".rsdeck").join("league");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Copies data from the app's previous name once. The old folder is left as it was.
pub fn migrate() -> Result<()> {
    let Some(old) = dirs::home_dir().map(|h| h.join(".riftdeck")) else { return Ok(()) };
    let new = league_dir()?;
    for file in ["stats.db", "settings.json"] {
        let (from, to) = (old.join(file), new.join(file));
        if from.exists() && !to.exists() {
            std::fs::copy(from, to)?;
        }
    }
    Ok(())
}

fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // A crash mid-write must not leave a half file that later reads as valid data.
    let temp = path.with_extension("tmp");
    std::fs::write(&temp, bytes)?;
    std::fs::rename(temp, path)?;
    Ok(())
}

pub fn save_json<T: Serialize>(relative: &str, value: &T) -> Result<()> {
    write(&league_dir()?.join(relative), &serde_json::to_vec(value)?)
}

pub fn load_json<T: DeserializeOwned>(relative: &str, max_age: Option<Duration>) -> Option<T> {
    let path = league_dir().ok()?.join(relative);
    if let Some(max) = max_age {
        let age = path.metadata().ok()?.modified().ok()?.elapsed().unwrap_or_default();
        if age > max {
            return None;
        }
    }
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

pub fn has_match(id: i64) -> bool {
    league_dir().is_ok_and(|d| d.join(format!("matches/{id}.json")).exists())
}

pub fn save_match(id: i64, game: &Value, timeline: &Value) -> Result<()> {
    save_json(&format!("matches/{id}.json"), &serde_json::json!({ "game": game, "timeline": timeline }))
}

pub fn load_match(id: i64) -> Option<(Value, Value)> {
    let mut v: Value = load_json(&format!("matches/{id}.json"), None)?;
    Some((v["game"].take(), v["timeline"].take()))
}

pub fn delete_match(id: i64) {
    if let Ok(dir) = league_dir() {
        let _ = std::fs::remove_file(dir.join(format!("matches/{id}.json")));
    }
}

#[derive(Clone, Copy, Default)]
pub struct Usage {
    pub matches: u64,
    pub match_count: usize,
    pub images: u64,
    pub builds: u64,
}

fn files(dir: &Path) -> Vec<(PathBuf, std::fs::Metadata)> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        match entry.metadata() {
            Ok(m) if m.is_dir() => out.extend(files(&entry.path())),
            Ok(m) => out.push((entry.path(), m)),
            Err(_) => {}
        }
    }
    out
}

pub fn usage() -> Usage {
    let Ok(dir) = league_dir() else { return Usage::default() };
    let size = |list: &[(PathBuf, std::fs::Metadata)]| list.iter().map(|f| f.1.len()).sum();
    let matches = files(&dir.join("matches"));
    Usage {
        matches: size(&matches),
        match_count: matches.len(),
        images: size(&files(&dir.join("cache/images"))),
        builds: size(&files(&dir.join("cache/builds"))),
    }
}

/// Only removes files the app can download again.
pub fn clear_cache() -> Result<()> {
    let cache = league_dir()?.join("cache");
    for part in ["images", "builds", "augments"] {
        let dir = cache.join(part);
        if dir.exists() {
            std::fs::remove_dir_all(dir)?;
        }
    }
    Ok(())
}

pub fn trim_images(limit_mb: u64) {
    if let (Ok(dir), true) = (league_dir(), limit_mb > 0) {
        trim(&dir.join("cache/images"), limit_mb * 1024 * 1024);
    }
}

/// Deletes the oldest files until the folder fits.
fn trim(dir: &Path, limit: u64) {
    let mut list = files(dir);
    let mut total: u64 = list.iter().map(|f| f.1.len()).sum();
    list.sort_by_key(|f| f.1.modified().ok());
    for (path, meta) in list {
        if total <= limit {
            break;
        }
        if std::fs::remove_file(path).is_ok() {
            total -= meta.len();
        }
    }
}

pub fn image_path(url: &str) -> Option<PathBuf> {
    let name: String =
        url.trim_start_matches("https://").chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' { c } else { '_' }).collect();
    Some(league_dir().ok()?.join("cache").join("images").join(name))
}

pub fn save_image(url: &str, bytes: &[u8]) {
    if let Some(path) = image_path(url) {
        let _ = write(&path, bytes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trimming_removes_the_oldest_first() {
        let dir = std::env::temp_dir().join(format!("rsdeck-trim-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["a", "b", "c"] {
            std::fs::write(dir.join(name), [0; 100]).unwrap();
            std::thread::sleep(Duration::from_millis(20));
        }
        trim(&dir, 250);
        let left = |n: &str| dir.join(n).exists();
        assert!(!left("a") && left("b") && left("c"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}