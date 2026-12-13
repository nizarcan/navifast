use super::{Journal, MAX_ENTRIES};
use crate::navidrome::api::Catalogue;
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
};
const MAX_BYTES: u64 = 16 * 1024 * 1024;
pub(super) fn path(root: &Path, scope: &str) -> Result<PathBuf, String> {
    if scope.len() != 64 || !scope.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Invalid sync account.".into());
    }
    Ok(root.join(format!("{scope}.json")))
}
fn favorites_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".favorites");
    path.with_file_name(name)
}
pub(super) struct Loaded {
    pub journal: Journal,
    pub existed: bool,
    pub recovered: bool,
}
pub(super) fn load_state(path: &Path, scope: &str) -> Result<Loaded, String> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Loaded {
                journal: Journal::new(scope.into()),
                existed: false,
                recovered: false,
            });
        }
        Err(_) => return Err("Could not read pending changes. Check folder permissions.".into()),
    };
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Could not read pending changes.")?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("The pending changes file is too large.".into());
    }
    let mut journal: Journal = serde_json::from_slice(&bytes)
        .map_err(|_| "The pending changes file is damaged. It has been kept for recovery.")?;
    if journal.version != 1
        || journal.scope != scope
        || journal.pending.len() > MAX_ENTRIES
        || journal.ratings.len() > MAX_ENTRIES
        || journal.favorite_guards.len() > MAX_ENTRIES
        || journal.ratings.iter().any(|(key, work)| {
            !matches!(work, super::Work::Rating { .. }) || key != &work.key() || !work.valid()
        })
        || journal
            .pending
            .iter()
            .any(|(key, entry)| key != &entry.work.key() || !entry.work.valid())
    {
        return Err(
            "The pending changes file is incompatible. It has been kept for recovery.".into(),
        );
    }
    if let Ok(fav_file) = std::fs::File::open(favorites_path(path)) {
        let mut fav_bytes = Vec::new();
        if fav_file
            .take(MAX_BYTES + 1)
            .read_to_end(&mut fav_bytes)
            .is_ok()
            && fav_bytes.len() as u64 <= MAX_BYTES
            && let Ok(favorites) = serde_json::from_slice::<Catalogue>(&fav_bytes)
        {
            journal.favorites = Arc::new(favorites);
        }
    }
    let recovered = journal.recover();
    Ok(Loaded {
        journal,
        existed: true,
        recovered,
    })
}
#[cfg(test)]
pub(super) fn load(path: &Path, scope: &str) -> Result<Journal, String> {
    load_state(path, scope).map(|loaded| loaded.journal)
}
pub(super) fn save_parts(
    path: &Path,
    journal: &Journal,
    save_journal: bool,
    save_favorites: bool,
) -> Result<(), String> {
    let parent = path.parent().ok_or("Invalid sync folder.")?;
    std::fs::create_dir_all(parent).map_err(|_| {
        "Changes could not be saved. Keep the app open, free disk space or fix folder permissions, then retry."
            .to_owned()
    })?;
    if save_favorites {
        crate::util::write_json_atomic(
            &favorites_path(path),
            journal.favorites.as_ref(),
            MAX_BYTES as usize,
        )
        .map_err(|_| {
            "Changes could not be saved. Keep the app open, free disk space or fix folder permissions, then retry."
                .to_owned()
        })?;
    }
    if save_journal {
        crate::util::write_json_atomic(path, journal, MAX_BYTES as usize).map_err(|_| {
            "Changes could not be saved. Keep the app open, free disk space or fix folder permissions, then retry."
                .to_owned()
        })?;
    }
    Ok(())
}
#[cfg(test)]
pub(super) fn save(path: &Path, journal: &Journal) -> Result<(), String> {
    let has_favorites = !journal.favorites.song.is_empty()
        || !journal.favorites.album.is_empty()
        || !journal.favorites.artist.is_empty();
    save_parts(path, journal, true, has_favorites)
}
