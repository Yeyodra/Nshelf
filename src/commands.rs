use std::fs;
use std::path::PathBuf;

use serde::Serialize;
use tauri::State;

use crate::config::{self, ActivityEntry, AppConfig, Rule, Settings};
use crate::state::SharedState;

#[derive(Serialize)]
pub struct StatusPayload {
    pub running: bool,
    pub active_rules: usize,
    pub total_rules: usize,
    pub version: String,
}

#[tauri::command]
pub fn get_config(state: State<'_, SharedState>) -> AppConfig {
    state.config.read().clone()
}

#[tauri::command]
pub fn get_activity(state: State<'_, SharedState>) -> Vec<ActivityEntry> {
    state.activity.lock().clone()
}

#[tauri::command]
pub fn get_status(state: State<'_, SharedState>) -> StatusPayload {
    let cfg = state.config.read();
    let active = cfg.rules.iter().filter(|r| r.enabled).count();
    StatusPayload {
        running: state.is_running(),
        active_rules: active,
        total_rules: cfg.rules.len(),
        version: env!("CARGO_PKG_VERSION").to_string(),
    }
}

#[tauri::command]
pub fn set_running(state: State<'_, SharedState>, running: bool) -> Result<(), String> {
    state.set_running(running);
    Ok(())
}

#[tauri::command]
pub fn save_rule(state: State<'_, SharedState>, rule: Rule) -> Result<AppConfig, String> {
    {
        let mut cfg = state.config.write();
        if let Some(existing) = cfg.rules.iter_mut().find(|r| r.id == rule.id) {
            *existing = rule.clone();
        } else {
            cfg.rules.push(rule.clone());
        }
        config::save_config(&cfg).map_err(|e| e.to_string())?;
    }
    restart_rule(&state, &rule)?;
    Ok(state.config.read().clone())
}

#[tauri::command]
pub fn delete_rule(state: State<'_, SharedState>, id: String) -> Result<AppConfig, String> {
    {
        let mut cfg = state.config.write();
        cfg.rules.retain(|r| r.id != id);
        config::save_config(&cfg).map_err(|e| e.to_string())?;
    }
    state.watchers.lock().stop(&id);
    Ok(state.config.read().clone())
}

#[tauri::command]
pub fn toggle_rule(state: State<'_, SharedState>, id: String, enabled: bool) -> Result<AppConfig, String> {
    let rule_opt = {
        let mut cfg = state.config.write();
        let updated = if let Some(r) = cfg.rules.iter_mut().find(|r| r.id == id) {
            r.enabled = enabled;
            Some(r.clone())
        } else {
            None
        };
        if updated.is_some() {
            config::save_config(&cfg).map_err(|e| e.to_string())?;
        }
        updated
    };
    if let Some(r) = rule_opt {
        restart_rule(&state, &r)?;
    }
    Ok(state.config.read().clone())
}

#[tauri::command]
pub fn save_settings(state: State<'_, SharedState>, settings: Settings) -> Result<AppConfig, String> {
    let mut cfg = state.config.write();
    cfg.settings = settings;
    config::save_config(&cfg).map_err(|e| e.to_string())?;
    Ok(cfg.clone())
}

#[tauri::command]
pub fn undo_activity(state: State<'_, SharedState>, id: String) -> Result<(), String> {
    let mut act = state.activity.lock();
    let Some(entry) = act.iter_mut().find(|e| e.id == id) else {
        return Err("Entri tidak ditemukan".into());
    };
    if entry.undone {
        return Err("Sudah di-undo".into());
    }
    let src = PathBuf::from(&entry.dest);
    let dst = PathBuf::from(&entry.source);
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    // Kalau di tujuan asal sudah ada, pakai nama unik
    let final_dst = if dst.exists() {
        crate::mover::unique_destination(
            dst.parent().unwrap_or(&PathBuf::from(".")),
            &dst.file_name().unwrap().to_string_lossy(),
        )
    } else {
        dst
    };
    fs::rename(&src, &final_dst)
        .or_else(|_| fs::copy(&src, &final_dst).map(|_| ()).and_then(|_| fs::remove_file(&src)))
        .map_err(|e| e.to_string())?;
    entry.undone = true;
    let snapshot = act.clone();
    drop(act);
    let _ = config::save_activity(&snapshot);
    Ok(())
}

#[tauri::command]
pub fn dry_run(state: State<'_, SharedState>, rule_id: String) -> Result<Vec<String>, String> {
    let rule = state
        .config
        .read()
        .rules
        .iter()
        .find(|r| r.id == rule_id)
        .cloned()
        .ok_or("Rule tidak ditemukan")?;

    let path = PathBuf::from(&rule.watch_dir);
    if !path.is_dir() {
        return Err("Folder watch tidak ada".into());
    }
    let mut matches = Vec::new();
    let iter = fs::read_dir(&path).map_err(|e| e.to_string())?;
    for entry in iter.flatten() {
        let p = entry.path();
        if crate::mover::matches_rule(&p, &rule) {
            matches.push(p.to_string_lossy().into_owned());
        }
    }
    Ok(matches)
}

#[tauri::command]
pub fn run_now(state: State<'_, SharedState>, rule_id: String) -> Result<(), String> {
    let rule = state
        .config
        .read()
        .rules
        .iter()
        .find(|r| r.id == rule_id)
        .cloned()
        .ok_or("Rule tidak ditemukan")?;
    let shared: SharedState = state.inner().clone();
    crate::watcher::run_now(&rule, shared);
    Ok(())
}

#[tauri::command]
pub fn open_config_dir() -> Result<String, String> {
    let dir = config::config_dir().map_err(|e| e.to_string())?;
    Ok(dir.to_string_lossy().into_owned())
}

fn restart_rule(state: &State<'_, SharedState>, rule: &Rule) -> Result<(), String> {
    let shared: SharedState = state.inner().clone();
    let mut w = shared.watchers.lock();
    w.stop(&rule.id);
    w.start(rule.clone(), shared.clone()).map_err(|e| e.to_string())
}
