use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

/// Struktur 1 rule watcher
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Rule {
    pub id: String,
    pub name: String,
    /// Folder yang di-watch
    pub watch_dir: String,
    /// Folder tujuan
    pub dest_dir: String,
    /// List ekstensi tanpa titik, contoh: ["png", "jpg"]
    pub extensions: Vec<String>,
    /// Glob pattern opsional (contoh: "invoice_*.pdf"). Kalau ada, dicek juga.
    #[serde(default)]
    pub patterns: Vec<String>,
    /// Rule aktif atau pause
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Sertakan file di subfolder juga?
    #[serde(default)]
    pub recursive: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Settings {
    #[serde(default)]
    pub autostart: bool,
    #[serde(default = "default_true")]
    pub minimize_to_tray_on_close: bool,
    #[serde(default = "default_true")]
    pub start_hidden: bool,
    /// Delay tunggu file stabil (ms) sebelum mindah
    #[serde(default = "default_settle")]
    pub settle_ms: u64,
    #[serde(default = "default_true")]
    pub notifications: bool,
}

fn default_settle() -> u64 {
    1500
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AppConfig {
    #[serde(default)]
    pub rules: Vec<Rule>,
    #[serde(default)]
    pub settings: Settings,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActivityEntry {
    pub id: String,
    pub rule_id: String,
    pub rule_name: String,
    pub source: String,
    pub dest: String,
    pub ts: DateTime<Utc>,
    pub undone: bool,
}

/// Path folder config (%APPDATA%\Nshelf)
pub fn config_dir() -> Result<PathBuf> {
    let base = dirs::config_dir().context("Tidak bisa resolve config_dir OS")?;
    let dir = base.join("Nshelf");
    if !dir.exists() {
        fs::create_dir_all(&dir).with_context(|| format!("Gagal bikin {dir:?}"))?;
    }
    Ok(dir)
}

pub fn config_path() -> Result<PathBuf> {
    Ok(config_dir()?.join("config.json"))
}

pub fn activity_path() -> Result<PathBuf> {
    Ok(config_dir()?.join("activity.json"))
}

pub fn load_config() -> Result<AppConfig> {
    let path = config_path()?;
    if !path.exists() {
        return Ok(AppConfig::default());
    }
    let raw = fs::read_to_string(&path).with_context(|| format!("Baca {path:?}"))?;
    let mut cfg: AppConfig = serde_json::from_str(&raw).unwrap_or_default();
    // Normalisasi ekstensi: split yang salah input, lowercase, tanpa titik
    for r in &mut cfg.rules {
        let mut seen = std::collections::HashSet::new();
        let mut normalized: Vec<String> = Vec::new();
        for e in r.extensions.iter() {
            for part in e.split(|c: char| c == ',' || c == ';' || c.is_whitespace() || c == '.') {
                let p = part.trim().to_lowercase();
                if !p.is_empty() && seen.insert(p.clone()) {
                    normalized.push(p);
                }
            }
        }
        r.extensions = normalized;
    }
    Ok(cfg)
}

pub fn save_config(cfg: &AppConfig) -> Result<()> {
    let path = config_path()?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_string_pretty(cfg)?)?;
    fs::rename(&tmp, &path)?;
    Ok(())
}

pub fn load_activity() -> Vec<ActivityEntry> {
    let Ok(path) = activity_path() else {
        return vec![];
    };
    if !path.exists() {
        return vec![];
    }
    let Ok(raw) = fs::read_to_string(&path) else {
        return vec![];
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_activity(entries: &[ActivityEntry]) -> Result<()> {
    let path = activity_path()?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_string_pretty(entries)?)?;
    fs::rename(&tmp, &path)?;
    Ok(())
}
