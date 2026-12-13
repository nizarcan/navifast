use super::*;
use std::io::Read;

struct Handle {
    cache: Cache,
    id: u64,
}
#[derive(Clone)]
pub struct Lease(Arc<Handle>);
impl Lease {
    pub(crate) fn invalidate(&self) {
        let mut guard = self.0.cache.0.lock().unwrap_or_else(|p| p.into_inner());
        let state = &mut *guard;
        if let Some(entry) = state.entries.get_mut(&self.0.id) {
            entry.retiring = true;
            if entry.pins == 0 {
                state.has_unpinned_retiring = true;
            }
            if state.current.get(&entry.record.key) == Some(&self.0.id) {
                state.current.remove(&entry.record.key);
            }
        }
    }
    pub(super) fn new(cache: Cache, id: u64) -> Self {
        Self(Arc::new(Handle { cache, id }))
    }
    pub(crate) fn length(&self) -> Option<u64> {
        let state = self.0.cache.0.lock().unwrap_or_else(|p| p.into_inner());
        state.entries.get(&self.0.id)?.record.length
    }
    pub(crate) fn complete_length(&self) -> Option<u64> {
        let state = self.0.cache.0.lock().unwrap_or_else(|p| p.into_inner());
        let record = &state.entries.get(&self.0.id)?.record;
        record.complete().then_some(record.length).flatten()
    }
    pub(crate) fn read(&self, position: u64, maximum: usize) -> Option<Vec<u8>> {
        let (start, expected_len, expected_sha, path) = {
            let state = self.0.cache.0.lock().unwrap_or_else(|p| p.into_inner());
            let entry = state.entries.get(&self.0.id)?;
            let (&start, block) = entry
                .record
                .blocks
                .range(position.saturating_sub(BLOCK as u64)..=position)
                .rev()
                .find(|(start, block)| **start + u64::from(block.bytes) > position)?;
            (
                start,
                block.bytes as usize,
                block.sha256.clone(),
                storage::block_path(&entry.path, start),
            )
        };
        // Read and hash outside the global cache mutex.
        let bytes = std::fs::File::open(&path).ok().and_then(|file| {
            let mut bytes = Vec::with_capacity(expected_len);
            file.take(BLOCK as u64 + 1).read_to_end(&mut bytes).ok()?;
            (bytes.len() == expected_len && format!("{:x}", Sha256::digest(&bytes)) == expected_sha)
                .then_some(bytes)
        });
        match bytes {
            Some(mut bytes) => {
                let offset = (position - start) as usize;
                if offset > 0 {
                    bytes.drain(..offset);
                }
                bytes.truncate(maximum);
                Some(bytes)
            }
            None => {
                let removed = std::fs::remove_file(&path);
                let mut guard = self.0.cache.0.lock().unwrap_or_else(|p| p.into_inner());
                let state = &mut *guard;
                if let Some(entry) = state.entries.get_mut(&self.0.id) {
                    match removed {
                        Ok(()) => {
                            if let Some(removed) = entry.record.blocks.remove(&start) {
                                let size = u64::from(removed.bytes);
                                entry.bytes = entry.bytes.saturating_sub(size);
                                entry.dirty = BLOCK;
                                state.bytes = state.bytes.saturating_sub(size);
                            }
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                            if let Some(removed) = entry.record.blocks.remove(&start) {
                                let size = u64::from(removed.bytes);
                                entry.bytes = entry.bytes.saturating_sub(size);
                                entry.dirty = BLOCK;
                                state.bytes = state.bytes.saturating_sub(size);
                            }
                        }
                        Err(_) => {
                            entry.retiring = true;
                            if entry.pins == 0 {
                                state.has_unpinned_retiring = true;
                            }
                            if state.current.get(&entry.record.key) == Some(&self.0.id) {
                                state.current.remove(&entry.record.key);
                            }
                        }
                    }
                    state.emit(true);
                }
                None
            }
        }
    }
    /// Cache misses and cache-write failures never become streaming failures.
    pub(crate) fn store(&self, start: u64, bytes: &[u8], length: Option<u64>) {
        if bytes.is_empty()
            || bytes.len() > BLOCK
            || start.checked_add(bytes.len() as u64).is_none()
        {
            return;
        }
        // Compute digest outside the global cache mutex.
        let sha256 = format!("{:x}", Sha256::digest(bytes));
        let (path, added) = {
            let state = self.0.cache.0.lock().unwrap_or_else(|p| p.into_inner());
            let Some(entry) = state.entries.get(&self.0.id) else {
                return;
            };
            if !state.config.enabled
                || entry.retiring
                || entry.failed
                || (entry.record.blocks.len() >= 32768 && !entry.record.blocks.contains_key(&start))
            {
                return;
            }
            let previous = entry
                .record
                .blocks
                .get(&start)
                .map_or(0, |b| u64::from(b.bytes));
            let added = (bytes.len() as u64).saturating_sub(previous);
            (entry.path.clone(), added)
        };
        self.0.cache.evict_unlocked(added);
        {
            let state = self.0.cache.0.lock().unwrap_or_else(|p| p.into_inner());
            let Some(entry) = state.entries.get(&self.0.id) else {
                return;
            };
            if !state.config.enabled
                || entry.retiring
                || entry.failed
                || state.bytes.saturating_add(added) > state.config.bytes()
            {
                return;
            }
        }
        // Write the block file outside the global cache mutex.
        if storage::write(&path, start, bytes).is_err() {
            let mut state = self.0.cache.0.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(entry) = state.entries.get_mut(&self.0.id) {
                entry.failed = true;
            }
            state.error = Some("Audio could not be cached. Streaming continues. Free disk space or check folder permissions, then retry.".into());
            state.emit(true);
            return;
        }
        let checkpoint_snapshot = {
            let mut guard = self.0.cache.0.lock().unwrap_or_else(|p| p.into_inner());
            let state = &mut *guard;
            if !state.config.enabled {
                return;
            }
            let Some(entry) = state.entries.get_mut(&self.0.id) else {
                return;
            };
            if entry.retiring || entry.failed {
                return;
            }
            let previous = entry
                .record
                .blocks
                .get(&start)
                .map_or(0, |b| u64::from(b.bytes));
            entry.record.blocks.insert(
                start,
                Block {
                    bytes: bytes.len() as u32,
                    sha256,
                },
            );
            if length.is_some() {
                entry.record.length = length;
            }
            let new_len = bytes.len() as u64;
            entry.bytes = entry.bytes.saturating_sub(previous) + new_len;
            entry.dirty = entry.dirty.saturating_add(bytes.len());
            // Check coverage only when this block reaches EOF, not once per buffered block.
            let checkpoint = entry.dirty >= 1024 * 1024
                || (entry
                    .record
                    .length
                    .is_some_and(|length| start + new_len >= length)
                    && entry.record.complete());
            let snap = checkpoint.then(|| {
                entry.dirty = 0;
                (entry.path.clone(), entry.record.clone())
            });
            state.bytes = state.bytes.saturating_sub(previous) + new_len;
            state.emit(false);
            snap
        };
        if let Some((path, record)) = checkpoint_snapshot {
            self.0
                .cache
                .write_manifest_unlocked(self.0.id, &path, &record);
        }
    }
    pub(crate) fn finish(&self, length: u64) {
        let snapshot = {
            let mut state = self.0.cache.0.lock().unwrap_or_else(|p| p.into_inner());
            let snap = if let Some(entry) = state.entries.get_mut(&self.0.id)
                && !entry.retiring
                && !entry.failed
            {
                entry.record.length = Some(length);
                entry.dirty = 0;
                Some((entry.path.clone(), entry.record.clone()))
            } else {
                None
            };
            if snap.is_some() {
                state.emit(true);
            }
            snap
        };
        if let Some((path, record)) = snapshot {
            self.0
                .cache
                .write_manifest_unlocked(self.0.id, &path, &record);
        }
    }
}
impl Cache {
    fn write_manifest_unlocked(&self, id: u64, path: &std::path::Path, record: &Record) {
        if storage::manifest(path, record).is_err() {
            let mut state = self.0.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(entry) = state.entries.get_mut(&id) {
                entry.failed = true;
            }
            state.error = Some(
                "The audio cache index could not be saved. Streaming continues without saving new bytes."
                    .into(),
            );
            state.emit(true);
        }
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        let snapshot = {
            let mut guard = self.cache.0.lock().unwrap_or_else(|p| p.into_inner());
            let state = &mut *guard;
            let mut snap = None;
            if let Some(entry) = state.entries.get_mut(&self.id) {
                entry.pins = entry.pins.saturating_sub(1);
                // Another lease on the same entry may still store its first block.
                if entry.pins == 0 && entry.record.blocks.is_empty() {
                    entry.retiring = true;
                    if state.current.get(&entry.record.key) == Some(&self.id) {
                        state.current.remove(&entry.record.key);
                    }
                }
                if entry.pins == 0 && entry.retiring {
                    state.has_unpinned_retiring = true;
                }
                if !entry.retiring && entry.dirty > 0 {
                    entry.dirty = 0;
                    snap = Some((entry.path.clone(), entry.record.clone()));
                }
            }
            snap
        };
        if let Some((path, record)) = snapshot {
            self.cache.write_manifest_unlocked(self.id, &path, &record);
        }
        self.cache.evict_unlocked(0);
        self.cache
            .0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .emit(true);
    }
}
