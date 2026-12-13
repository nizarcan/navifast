//! Disposable streamed bytes. Explicit downloads never enter this store.
use super::{api::Song, quality::Quality};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

mod lease;
mod storage;
pub use lease::Lease;
const BLOCK: usize = 256 * 1024;
const MAX_ENTRIES: usize = 4096;
const RETENTION: u64 = 7 * 24 * 60 * 60;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Config {
    pub enabled: bool,
    pub limit_mib: u32,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: false,
            limit_mib: 1024,
        }
    }
}
impl Config {
    pub const LIMITS: [u32; 6] = [128, 512, 1024, 2048, 4096, 8192];
    pub fn normalized(self) -> Self {
        Self {
            limit_mib: self.limit_mib.clamp(128, 8192),
            ..self
        }
    }
    fn bytes(self) -> u64 {
        u64::from(self.limit_mib) * 1024 * 1024
    }
}
#[derive(Clone, Debug, Default)]
pub struct Summary {
    pub revision: u64,
    pub bytes: u64,
    pub retiring: u64,
    pub error: Option<String>,
}
pub fn key(scope: &str, song: &Song, quality: Quality, ranged: bool, offset: f64) -> String {
    // Length-prefix every field. No request URL, credential, or server token is retained.
    let mut hash = Sha256::new();
    for field in [scope, &song.id, &song.suffix] {
        hash.update((field.len() as u64).to_le_bytes());
        hash.update(field.as_bytes());
    }
    hash.update(song.size.unwrap_or(0).to_le_bytes());
    hash.update(song.duration.to_bits().to_le_bytes());
    hash.update(quality.kbps().unwrap_or(0).to_le_bytes());
    hash.update([u8::from(ranged)]);
    hash.update(if ranged { 0 } else { offset.to_bits() }.to_le_bytes());
    format!("{:x}", hash.finalize())
}
#[derive(Clone, Serialize, Deserialize)]
struct Block {
    bytes: u32,
    sha256: String,
}
#[derive(Clone, Serialize, Deserialize)]
struct Record {
    version: u32,
    key: String,
    created: u64,
    touched: u64,
    length: Option<u64>,
    blocks: BTreeMap<u64, Block>,
}
impl Record {
    fn bytes(&self) -> u64 {
        self.blocks.values().map(|b| u64::from(b.bytes)).sum()
    }
    fn complete(&self) -> bool {
        let Some(length) = self.length.filter(|n| *n > 0) else {
            return false;
        };
        let mut end = 0;
        for (start, block) in &self.blocks {
            if *start > end {
                return false;
            }
            end = end.max(start.saturating_add(u64::from(block.bytes)));
            if end >= length {
                return true;
            }
        }
        false
    }
}
struct Entry {
    record: Record,
    bytes: u64,
    path: PathBuf,
    pins: usize,
    retiring: bool,
    evicting: bool,
    failed: bool,
    dirty: usize,
}
struct State {
    root: Option<PathBuf>,
    config: Config,
    entries: BTreeMap<u64, Entry>,
    current: BTreeMap<String, u64>,
    serial: u64,
    access: u64,
    revision: u64,
    bytes: u64,
    has_unpinned_retiring: bool,
    error: Option<String>,
    notify: Arc<dyn Fn(Summary) + Send + Sync>,
    reported: Instant,
}
#[derive(Clone)]
pub struct Cache(Arc<Mutex<State>>);
impl Default for Cache {
    fn default() -> Self {
        Self::new(Arc::new(|_| {}))
    }
}
impl Cache {
    pub(crate) fn new(notify: Arc<dyn Fn(Summary) + Send + Sync>) -> Self {
        Self(Arc::new(Mutex::new(State {
            root: None,
            config: Config::default(),
            entries: BTreeMap::new(),
            current: BTreeMap::new(),
            serial: 0,
            access: 0,
            revision: 0,
            bytes: 0,
            has_unpinned_retiring: false,
            error: None,
            notify,
            reported: Instant::now(),
        })))
    }
    /// Called on a blocking worker, never by the UI or audio callback.
    pub(crate) fn configure(&self, root: PathBuf, config: Config, clear: bool) {
        let needs_load = self
            .0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .root
            .is_none();
        let loaded = if needs_load {
            Some(storage::load(&root))
        } else {
            None
        };
        {
            let mut state = self.0.lock().unwrap_or_else(|p| p.into_inner());
            state.revision = state.revision.wrapping_add(1);
            state.config = config.normalized();
            state.error = None;
            if state.root.is_none()
                && let Some(result) = loaded
            {
                match result {
                    Ok(entries) => {
                        for (path, record) in entries {
                            state.serial += 1;
                            let serial = state.serial;
                            let entry_bytes = record.bytes();
                            state.bytes += entry_bytes;
                            state.access = state.access.max(record.touched);
                            let retiring = record.created.saturating_add(RETENTION) < now();
                            if retiring {
                                state.has_unpinned_retiring = true;
                            }
                            if !retiring
                                && let Some(old) = state.current.insert(record.key.clone(), serial)
                            {
                                let old_entry = state.entries.get_mut(&old).unwrap();
                                old_entry.retiring = true;
                                if old_entry.pins == 0 {
                                    state.has_unpinned_retiring = true;
                                }
                            }
                            state.entries.insert(
                                serial,
                                Entry {
                                    record,
                                    bytes: entry_bytes,
                                    path,
                                    pins: 0,
                                    retiring,
                                    evicting: false,
                                    failed: false,
                                    dirty: 0,
                                },
                            );
                        }
                    }
                    Err(error) => {
                        state.error = Some(error);
                        state.emit(true);
                        return;
                    }
                }
                state.root = Some(root);
            }
            for entry in state.entries.values_mut() {
                entry.failed = false;
            }
            if clear || !state.config.enabled {
                let state = &mut *state;
                state.current.clear();
                for entry in state.entries.values_mut() {
                    entry.retiring = true;
                    if entry.pins == 0 {
                        state.has_unpinned_retiring = true;
                    }
                }
            }
        }
        self.evict_unlocked(0);
        self.0.lock().unwrap_or_else(|p| p.into_inner()).emit(true);
    }
    pub(crate) fn evict_unlocked(&self, required: u64) {
        let victims = self
            .0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .plan_eviction(required);
        if victims.is_empty() {
            return;
        }
        let mut results = Vec::with_capacity(victims.len());
        for (id, path) in victims {
            let removed = std::fs::remove_dir_all(&path).or_else(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    Ok(())
                } else {
                    Err(e)
                }
            });
            results.push((id, removed.is_ok()));
        }
        let mut state = self.0.lock().unwrap_or_else(|p| p.into_inner());
        state.finish_eviction(results);
    }
    pub(crate) fn open(&self, key: String, forward: bool) -> Option<Lease> {
        let root = {
            let mut state = self.0.lock().unwrap_or_else(|p| p.into_inner());
            if !state.config.enabled || state.root.is_none() || !storage::hash(&key) {
                return None;
            }
            state.access = state.access.saturating_add(1).max(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis()
                    .min(u128::from(u64::MAX)) as u64,
            );
            let touched = state.access;
            if let Some(id) = state.current.get(&key).copied() {
                let entry = state.entries.get_mut(&id).unwrap();
                if entry.evicting
                    || entry.record.created.saturating_add(RETENTION) < now()
                    || (forward && !entry.record.complete())
                {
                    entry.retiring = true;
                    if entry.pins == 0 {
                        state.has_unpinned_retiring = true;
                    }
                    state.current.remove(&key);
                } else {
                    entry.pins += 1;
                    entry.record.touched = touched;
                    return Some(Lease::new(self.clone(), id));
                }
            }
            state.root.clone()?
        };
        self.evict_unlocked(0);
        let path = root.join(format!("{key}-{:016x}", rand::random::<u64>()));
        if std::fs::create_dir_all(&root)
            .and_then(|()| std::fs::create_dir(&path))
            .is_err()
        {
            let mut state = self.0.lock().unwrap_or_else(|p| p.into_inner());
            state.error = Some("Audio cache is unavailable. Streaming continues without it. Check disk space and folder permissions.".into());
            state.emit(true);
            return None;
        }
        let mut state = self.0.lock().unwrap_or_else(|p| p.into_inner());
        if !state.config.enabled || state.entries.len() >= MAX_ENTRIES {
            drop(state);
            let _ = std::fs::remove_dir(&path);
            return None;
        }
        // Another concurrent open for the same key may have won the race.
        let touched = state.access;
        if let Some(id) = state.current.get(&key).copied()
            && let Some(entry) = state.entries.get_mut(&id)
            && !entry.evicting
            && entry.record.created.saturating_add(RETENTION) >= now()
            && (!forward || entry.record.complete())
        {
            entry.pins += 1;
            entry.record.touched = touched;
            drop(state);
            let _ = std::fs::remove_dir(&path);
            return Some(Lease::new(self.clone(), id));
        }
        let touched = state.access;
        state.serial = state.serial.wrapping_add(1);
        let serial = state.serial;
        state.current.insert(key.clone(), serial);
        state.entries.insert(
            serial,
            Entry {
                record: Record {
                    version: 1,
                    key,
                    created: now(),
                    touched,
                    length: None,
                    blocks: BTreeMap::new(),
                },
                bytes: 0,
                path,
                pins: 1,
                retiring: false,
                evicting: false,
                failed: false,
                dirty: 0,
            },
        );
        Some(Lease::new(self.clone(), serial))
    }
}
impl State {
    fn emit(&mut self, force: bool) {
        if !force && self.reported.elapsed() < Duration::from_millis(250) {
            return;
        }
        self.reported = Instant::now();
        (self.notify)(Summary {
            revision: self.revision,
            bytes: self.bytes,
            retiring: self
                .entries
                .values()
                .filter(|e| e.retiring)
                .map(|e| e.bytes)
                .sum(),
            error: self.error.clone(),
        });
    }
    fn plan_eviction(&mut self, required: u64) -> Vec<(u64, PathBuf)> {
        if self.bytes.saturating_add(required) <= self.config.bytes()
            && self.entries.len() < MAX_ENTRIES
            && !self.has_unpinned_retiring
        {
            return Vec::new();
        }
        let mut candidates: Vec<_> = self
            .entries
            .iter()
            .filter(|(_, e)| e.pins == 0 && !e.evicting)
            .map(|(id, e)| (*id, !e.retiring, e.record.touched, e.bytes))
            .collect();
        candidates.sort_by_key(|(_, live, touched, _)| (*live, *touched));
        let mut planned_bytes = self.bytes;
        let mut planned_count = self.entries.len();
        let mut victims = Vec::new();
        let mut remaining_unpinned_retiring = false;
        for (id, live, _, entry_bytes) in candidates {
            if live
                && planned_bytes.saturating_add(required) <= self.config.bytes()
                && planned_count < MAX_ENTRIES
            {
                break;
            }
            if let Some(entry) = self.entries.get_mut(&id) {
                entry.evicting = true;
                if self.current.get(&entry.record.key) == Some(&id) {
                    self.current.remove(&entry.record.key);
                }
                victims.push((id, entry.path.clone()));
                planned_bytes = planned_bytes.saturating_sub(entry_bytes);
                planned_count = planned_count.saturating_sub(1);
            } else if !live {
                remaining_unpinned_retiring = true;
            }
        }
        if !remaining_unpinned_retiring {
            self.has_unpinned_retiring = self
                .entries
                .values()
                .any(|e| e.retiring && e.pins == 0 && !e.evicting);
        }
        victims
    }
    fn finish_eviction(&mut self, results: Vec<(u64, bool)>) {
        for (id, ok) in results {
            if ok {
                if let Some(entry) = self.entries.remove(&id) {
                    self.bytes = self.bytes.saturating_sub(entry.bytes);
                    if self.current.get(&entry.record.key) == Some(&id) {
                        self.current.remove(&entry.record.key);
                    }
                }
            } else {
                if let Some(entry) = self.entries.get_mut(&id) {
                    entry.evicting = false;
                    if entry.retiring && entry.pins == 0 {
                        self.has_unpinned_retiring = true;
                    }
                }
                self.error = Some(
                    "Some cached files could not be removed. Check folder permissions and try Clear again."
                        .into(),
                );
            }
        }
    }
    #[cfg(test)]
    fn evict(&mut self, required: u64) {
        let victims = self.plan_eviction(required);
        let mut results = Vec::with_capacity(victims.len());
        for (id, path) in victims {
            let removed = std::fs::remove_dir_all(&path).or_else(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    Ok(())
                } else {
                    Err(e)
                }
            });
            results.push((id, removed.is_ok()));
        }
        self.finish_eviction(results);
    }
}
fn now() -> u64 {
    super::sync::now()
}

#[cfg(test)]
mod tests;
