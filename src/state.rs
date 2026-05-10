use parking_lot::{Mutex, RwLock};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::config::{ActivityEntry, AppConfig, Settings};
use crate::watcher::WatcherRegistry;

const MAX_ACTIVITY: usize = 500;

pub struct AppState {
    pub config: RwLock<AppConfig>,
    pub activity: Mutex<Vec<ActivityEntry>>,
    pub watchers: Mutex<WatcherRegistry>,
    pub running: AtomicBool,
}

impl AppState {
    pub fn new(config: AppConfig, activity: Vec<ActivityEntry>) -> Self {
        Self {
            config: RwLock::new(config),
            activity: Mutex::new(activity),
            watchers: Mutex::new(WatcherRegistry::new()),
            running: AtomicBool::new(true),
        }
    }

    pub fn settings(&self) -> Settings {
        self.config.read().settings.clone()
    }

    pub fn settle_ms(&self) -> u64 {
        self.config.read().settings.settle_ms
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    pub fn set_running(&self, v: bool) {
        self.running.store(v, Ordering::SeqCst);
    }

    pub fn push_activity(&self, entry: ActivityEntry) {
        let mut act = self.activity.lock();
        act.insert(0, entry);
        if act.len() > MAX_ACTIVITY {
            act.truncate(MAX_ACTIVITY);
        }
        let snapshot = act.clone();
        drop(act);
        // Persist async-ish (best effort)
        std::thread::spawn(move || {
            let _ = crate::config::save_activity(&snapshot);
        });
    }
}

pub type SharedState = Arc<AppState>;
