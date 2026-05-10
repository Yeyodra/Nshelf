use anyhow::Result;
use chrono::Utc;
use notify::{RecommendedWatcher, RecursiveMode};
use notify_debouncer_full::{new_debouncer, DebounceEventResult, Debouncer, RecommendedCache};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use crate::config::{ActivityEntry, Rule};
use crate::mover;
use crate::state::AppState;

/// Handle 1 watcher aktif (satu per rule)
pub struct WatcherHandle {
    #[allow(dead_code)]
    debouncer: Debouncer<RecommendedWatcher, RecommendedCache>,
    shutdown: Arc<Mutex<bool>>,
}

/// Registry semua watcher yg lagi jalan
#[derive(Default)]
pub struct WatcherRegistry {
    handles: HashMap<String, WatcherHandle>,
}

impl WatcherRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn stop_all(&mut self) {
        for (_, h) in self.handles.drain() {
            *h.shutdown.lock() = true;
        }
    }

    pub fn stop(&mut self, rule_id: &str) {
        if let Some(h) = self.handles.remove(rule_id) {
            *h.shutdown.lock() = true;
        }
    }

    pub fn active_ids(&self) -> Vec<String> {
        self.handles.keys().cloned().collect()
    }

    pub fn start(&mut self, rule: Rule, state: Arc<AppState>) -> Result<()> {
        if !rule.enabled {
            return Ok(());
        }
        let watch_path = PathBuf::from(&rule.watch_dir);
        if !watch_path.exists() {
            log::warn!("Watch folder tidak ada: {:?}", watch_path);
            return Ok(());
        }

        // Initial sweep: proses file yg udah ada duluan
        initial_sweep(&watch_path, &rule, &state);

        let (tx, rx) = mpsc::channel::<DebounceEventResult>();
        let mut debouncer = new_debouncer(Duration::from_millis(500), None, move |res| {
            let _ = tx.send(res);
        })?;

        let mode = if rule.recursive {
            RecursiveMode::Recursive
        } else {
            RecursiveMode::NonRecursive
        };
        debouncer.watch(&watch_path, mode)?;

        let shutdown = Arc::new(Mutex::new(false));
        let shutdown_c = shutdown.clone();
        let rule_c = rule.clone();
        let state_c = state.clone();

        thread::spawn(move || {
            log::info!("Watcher jalan untuk rule '{}' di {:?}", rule_c.name, watch_path);
            loop {
                if *shutdown_c.lock() {
                    log::info!("Watcher '{}' shutdown", rule_c.name);
                    break;
                }
                match rx.recv_timeout(Duration::from_millis(500)) {
                    Ok(Ok(events)) => {
                        for evt in events {
                            for p in &evt.paths {
                                handle_path(p, &rule_c, &state_c);
                            }
                        }
                    }
                    Ok(Err(errors)) => {
                        for e in errors {
                            log::warn!("notify error: {e}");
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        });

        self.handles.insert(
            rule.id.clone(),
            WatcherHandle {
                debouncer,
                shutdown,
            },
        );
        Ok(())
    }
}

fn handle_path(path: &Path, rule: &Rule, state: &Arc<AppState>) {
    if !state.is_running() {
        return;
    }
    if !path.exists() || !path.is_file() {
        return;
    }
    if !mover::matches_rule(path, rule) {
        return;
    }

    // Anti-loop: kalau file ini sudah di dalam folder tujuan, jangan pindah.
    // Berlaku terutama kalau dest_dir ada di dalam watch_dir dengan recursive ON.
    if mover::is_inside(path, Path::new(&rule.dest_dir)) {
        return;
    }

    let settle_ms = state.settle_ms();
    if let Err(e) = mover::wait_until_stable(path, settle_ms) {
        log::warn!("Lewat (tidak stabil): {path:?} — {e}");
        return;
    }

    let dest_dir = PathBuf::from(&rule.dest_dir);
    match mover::move_file(path, &dest_dir) {
        Ok(final_dest) => {
            log::info!("Dipindah: {:?} -> {:?}", path, final_dest);
            let entry = ActivityEntry {
                id: format!("{}", chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)),
                rule_id: rule.id.clone(),
                rule_name: rule.name.clone(),
                source: path.to_string_lossy().into_owned(),
                dest: final_dest.to_string_lossy().into_owned(),
                ts: Utc::now(),
                undone: false,
            };
            state.push_activity(entry);
        }
        Err(e) => log::error!("Gagal pindah {path:?}: {e}"),
    }
}

/// Scan folder saat watcher start untuk memproses file yang sudah ada.
fn initial_sweep(dir: &Path, rule: &Rule, state: &Arc<AppState>) {
    let rule = rule.clone();
    let state = state.clone();
    let dir = dir.to_path_buf();
    std::thread::spawn(move || {
        sweep_once(&dir, &rule, &state);
    });
}

fn sweep_once(dir: &Path, rule: &Rule, state: &Arc<AppState>) {
    // Jangan sweep ke dalam folder tujuan (mencegah loop)
    if mover::is_inside(dir, Path::new(&rule.dest_dir))
        || dir == Path::new(&rule.dest_dir)
    {
        return;
    }
    let Ok(iter) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in iter.flatten() {
        let p = entry.path();
        if p.is_dir() {
            if rule.recursive {
                sweep_once(&p, rule, state);
            }
            continue;
        }
        handle_path(&p, rule, state);
    }
}

/// Jalankan sweep satu kali untuk rule tertentu dari luar (contoh: tombol Run now).
pub fn run_now(rule: &Rule, state: Arc<AppState>) {
    let path = PathBuf::from(&rule.watch_dir);
    if !path.is_dir() {
        return;
    }
    let rule = rule.clone();
    std::thread::spawn(move || {
        sweep_once(&path, &rule, &state);
    });
}
