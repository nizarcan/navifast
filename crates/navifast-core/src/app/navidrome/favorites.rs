//! Account-local favorites. Every surface reads the same membership set.
//! Keep one write in flight per entity, even when the user changes their mind.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{Duration, Instant};

use super::{App, encode, presentation::decode};
use crate::model::Page;
use crate::navidrome::api::{Catalogue, Collection, FavoriteKind, NamedItem, RequestError};
use crate::navidrome::backend::{Event, Request};

impl FavoriteKind {
    pub fn uri(self, id: &str) -> String {
        let kind = match self {
            Self::Song => "track",
            Self::Album => "album",
            Self::Artist => "artist",
        };
        format!("navidrome:{kind}:{}", encode(id))
    }
}

pub use crate::navidrome::sync::Item;

impl Item {
    pub fn uri(&self) -> String {
        let (kind, id) = self.key();
        kind.uri(id)
    }
}

impl Catalogue {
    fn favorite(&self, kind: FavoriteKind, id: &str) -> Option<Item> {
        match kind {
            FavoriteKind::Song => self
                .song
                .iter()
                .find(|s| s.id == id)
                .cloned()
                .map(Item::Song),
            FavoriteKind::Album => self
                .album
                .iter()
                .find(|a| a.id == id)
                .cloned()
                .map(Item::Album),
            FavoriteKind::Artist => self
                .artist
                .iter()
                .find(|a| a.id == id)
                .cloned()
                .map(Item::Artist),
        }
    }
}

struct Edit {
    item: Item,
    confirmed: Option<bool>,
    desired: bool,
    sending: Option<bool>,
    // Only a read started after completion can retire this edit.
    after_request: u64,
    durable: bool,
}

pub struct Failure {
    pub item: Item,
    pub message: String,
    desired: bool,
}

#[derive(Default)]
pub struct State {
    pub list: Catalogue,
    members: HashSet<String>,
    edits: HashMap<String, Edit>,
    pub failures: BTreeMap<String, Failure>,
    pub ready: bool,
    pub revision: u64,
    pub loading: bool,
    pub error: Option<String>,
    request: u64,
    verify_at: Option<Instant>,
    backoff: u32,
}

impl State {
    pub(super) fn release(&mut self, uri: &str) {
        self.edits.remove(uri);
    }
    pub(super) fn discard(&mut self, item: &Item, starred: bool) {
        self.release(&item.uri());
        self.show(&item.uri(), item, starred);
    }
    fn cached(&self) -> Catalogue {
        let mut list = self.list.clone();
        let edits: Vec<_> = self
            .edits
            .values()
            .filter_map(|e| {
                e.durable
                    .then_some(e.confirmed.map(|c| (&e.item, c)))
                    .flatten()
            })
            .collect();
        if edits.is_empty() {
            return list;
        }
        let mut present_songs: HashSet<String> = list.song.iter().map(|s| s.id.clone()).collect();
        let mut present_albums: HashSet<String> = list.album.iter().map(|a| a.id.clone()).collect();
        let mut present_artists: HashSet<String> =
            list.artist.iter().map(|a| a.id.clone()).collect();
        let mut add_songs = Vec::new();
        let mut add_albums = Vec::new();
        let mut add_artists = Vec::new();
        let mut remove_songs = HashSet::new();
        let mut remove_albums = HashSet::new();
        let mut remove_artists = HashSet::new();
        for (item, starred) in edits {
            if starred {
                match item {
                    Item::Song(s) if present_songs.insert(s.id.clone()) => {
                        remove_songs.remove(&s.id);
                        add_songs.push(s.clone());
                    }
                    Item::Album(a) if present_albums.insert(a.id.clone()) => {
                        remove_albums.remove(&a.id);
                        add_albums.push(a.clone());
                    }
                    Item::Artist(a) if present_artists.insert(a.id.clone()) => {
                        remove_artists.remove(&a.id);
                        add_artists.push(a.clone());
                    }
                    _ => {}
                }
            } else {
                let (kind, id) = item.key();
                match kind {
                    FavoriteKind::Song if present_songs.remove(id) => {
                        remove_songs.insert(id.to_owned());
                    }
                    FavoriteKind::Album if present_albums.remove(id) => {
                        remove_albums.insert(id.to_owned());
                    }
                    FavoriteKind::Artist if present_artists.remove(id) => {
                        remove_artists.insert(id.to_owned());
                    }
                    _ => {}
                }
            }
        }
        if !remove_songs.is_empty() {
            list.song.retain(|s| !remove_songs.contains(&s.id));
        }
        if !remove_albums.is_empty() {
            list.album.retain(|a| !remove_albums.contains(&a.id));
        }
        if !remove_artists.is_empty() {
            list.artist.retain(|a| !remove_artists.contains(&a.id));
        }
        if !add_songs.is_empty() {
            add_songs.reverse();
            list.song.splice(0..0, add_songs);
        }
        if !add_albums.is_empty() {
            add_albums.reverse();
            list.album.splice(0..0, add_albums);
        }
        if !add_artists.is_empty() {
            add_artists.reverse();
            list.artist.splice(0..0, add_artists);
        }
        list
    }
    pub(super) fn restore(&mut self, list: Catalogue) {
        if !self.ready {
            self.received(self.request, Ok(list));
        }
    }
    pub(super) fn hold(&mut self, item: Item, desired: bool, pending: bool) {
        if !self.ready {
            self.ready = true;
            self.revision = self.revision.wrapping_add(1);
        }
        self.set(item.clone(), desired);
        let edit = self.edits.get_mut(&item.uri()).unwrap();
        edit.durable = pending;
        edit.sending = None;
        if !pending {
            edit.confirmed = Some(desired);
        }
        edit.after_request = self.request;
        self.verify_at = None;
        if !pending {
            self.backoff = 0;
            self.schedule_verify();
        }
    }

    pub fn contains(&self, uri: &str) -> Option<bool> {
        self.ready.then(|| self.members.contains(uri))
    }

    fn show(&mut self, uri: &str, item: &Item, starred: bool) {
        if starred == self.members.contains(uri) {
            return;
        }
        if starred {
            self.members.insert(uri.to_owned());
            match item {
                Item::Song(s) => self.list.song.insert(0, s.clone()),
                Item::Album(a) => self.list.album.insert(0, a.clone()),
                Item::Artist(a) => self.list.artist.insert(0, a.clone()),
            }
        } else {
            self.members.remove(uri);
            match item {
                Item::Song(s) => self.list.song.retain(|row| row.id != s.id),
                Item::Album(a) => self.list.album.retain(|row| row.id != a.id),
                Item::Artist(a) => self.list.artist.retain(|row| row.id != a.id),
            }
        }
        self.revision = self.revision.wrapping_add(1);
    }

    fn set(&mut self, item: Item, desired: bool) -> bool {
        let uri = item.uri();
        let confirmed = Some(self.members.contains(&uri));
        self.failures.remove(&uri);
        self.show(&uri, &item, desired);
        let edit = self.edits.entry(uri).or_insert(Edit {
            item,
            confirmed,
            desired,
            sending: None,
            after_request: self.request,
            durable: false,
        });
        edit.desired = desired;
        if edit.sending.is_some() {
            return false;
        }
        edit.sending = Some(desired);
        true
    }

    fn schedule_verify(&mut self) {
        self.verify_at = Some(Instant::now() + Duration::from_millis(350 << self.backoff.min(6)));
    }

    fn written(
        &mut self,
        uri: &str,
        sent: bool,
        result: Result<(), RequestError>,
    ) -> Option<(Item, bool)> {
        let edit = self.edits.get_mut(uri)?;
        if edit.sending != Some(sent) {
            return None;
        }
        edit.sending = None;
        edit.after_request = self.request;
        match result {
            Ok(()) => edit.confirmed = Some(sent),
            Err(error) => {
                if matches!(error, RequestError::Unconfirmed(_)) {
                    edit.confirmed = None;
                }
                if sent == edit.desired {
                    self.failures.insert(
                        uri.into(),
                        Failure {
                            item: edit.item.clone(),
                            desired: sent,
                            message: error.to_string(),
                        },
                    );
                    edit.desired = edit.confirmed.unwrap_or(sent);
                }
            }
        }
        if Some(edit.desired) != edit.confirmed && !self.failures.contains_key(uri) {
            edit.sending = Some(edit.desired);
            return Some((edit.item.clone(), edit.desired));
        }
        let item = edit.item.clone();
        let desired = edit.desired;
        self.show(uri, &item, desired);
        self.backoff = 0;
        self.schedule_verify();
        None
    }

    fn received(&mut self, request: u64, result: Result<Catalogue, String>) {
        if request != self.request {
            return;
        }
        self.loading = false;
        let list = match result {
            Ok(list) => list,
            Err(error) => {
                self.error = Some(error);
                return;
            }
        };
        self.ready = true;
        self.revision = self.revision.wrapping_add(1);
        self.error = None;
        self.members = list
            .song
            .iter()
            .map(|s| FavoriteKind::Song.uri(&s.id))
            .chain(list.album.iter().map(|a| FavoriteKind::Album.uri(&a.id)))
            .chain(list.artist.iter().map(|a| FavoriteKind::Artist.uri(&a.id)))
            .collect();
        self.list = list;
        self.failures.retain(|uri, failure| {
            self.edits.contains_key(uri) || self.members.contains(uri) != failure.desired
        });
        let mut add_songs = Vec::new();
        let mut add_albums = Vec::new();
        let mut add_artists = Vec::new();
        let mut remove_songs = HashSet::new();
        let mut remove_albums = HashSet::new();
        let mut remove_artists = HashSet::new();
        for (uri, edit) in std::mem::take(&mut self.edits) {
            let observed = self.members.contains(&uri);
            if !edit.durable && edit.sending.is_none() && request > edit.after_request {
                // A rejected write may concern an item another client already
                // changed or deleted. The first subsequent read resolves it.
                if let Some(failure) = self.failures.get(&uri) {
                    if observed == failure.desired {
                        self.failures.remove(&uri);
                    }
                    continue;
                }
                if observed == edit.desired {
                    continue;
                }
            }
            if edit.desired != observed {
                if edit.desired {
                    self.members.insert(uri.clone());
                    match &edit.item {
                        Item::Song(s) => add_songs.push(s.clone()),
                        Item::Album(a) => add_albums.push(a.clone()),
                        Item::Artist(a) => add_artists.push(a.clone()),
                    }
                } else {
                    self.members.remove(&uri);
                    let (kind, id) = edit.item.key();
                    match kind {
                        FavoriteKind::Song => {
                            remove_songs.insert(id.to_owned());
                        }
                        FavoriteKind::Album => {
                            remove_albums.insert(id.to_owned());
                        }
                        FavoriteKind::Artist => {
                            remove_artists.insert(id.to_owned());
                        }
                    }
                }
            }
            self.edits.insert(uri, edit);
        }
        if !remove_songs.is_empty() {
            self.list.song.retain(|s| !remove_songs.contains(&s.id));
        }
        if !remove_albums.is_empty() {
            self.list.album.retain(|a| !remove_albums.contains(&a.id));
        }
        if !remove_artists.is_empty() {
            self.list.artist.retain(|a| !remove_artists.contains(&a.id));
        }
        if !add_songs.is_empty() {
            add_songs.reverse();
            self.list.song.splice(0..0, add_songs);
        }
        if !add_albums.is_empty() {
            add_albums.reverse();
            self.list.album.splice(0..0, add_albums);
        }
        if !add_artists.is_empty() {
            add_artists.reverse();
            self.list.artist.splice(0..0, add_artists);
        }
        if self
            .edits
            .values()
            .any(|edit| !edit.durable && edit.sending.is_none())
        {
            self.backoff = self.backoff.saturating_add(1);
            self.schedule_verify();
        }
    }
}

impl App {
    // Resolve shared table, sidebar and player URIs against native metadata at click time.
    pub fn favorite_item(&self, uri: &str) -> Option<Item> {
        let (kind, encoded) = uri.strip_prefix("navidrome:")?.split_once(':')?;
        let id = decode(encoded).filter(|id| !id.is_empty())?;
        let kind = match kind {
            "track" => FavoriteKind::Song,
            "album" => FavoriteKind::Album,
            "artist" => FavoriteKind::Artist,
            _ => return None,
        };
        let search = &self.presentation.navidrome_search;
        let favorites = &self.presentation.navidrome_favorites;
        if let Some(item) = favorites
            .edits
            .get(uri)
            .map(|edit| edit.item.clone())
            .or_else(|| favorites.list.favorite(kind, &id))
            .or_else(|| search.catalogue.get()?.favorite(kind, &id))
        {
            return Some(item);
        }
        let collection = search.collection.get();
        match kind {
            FavoriteKind::Song => {
                let playlist = match collection {
                    Some(Collection::Playlist { songs, .. }) => songs.as_slice(),
                    _ => &[],
                };
                self.transport
                    .queue
                    .context()
                    .iter()
                    .chain(self.transport.song())
                    .chain(
                        self.transport
                            .queue
                            .upcoming()
                            .iter()
                            .filter_map(|e| self.transport.queue.song(e)),
                    )
                    .chain(playlist)
                    .chain(self.downloads.songs.iter())
                    .chain(
                        self.browse
                            .current()
                            .into_iter()
                            .flat_map(super::browse::Listing::songs),
                    )
                    .chain(self.album.iter().flat_map(|album| album.song.as_slice()))
                    .find(|s| s.id == id)
                    .cloned()
                    .map(Item::Song)
            }
            FavoriteKind::Album => {
                let discography = match collection {
                    Some(Collection::Artist { albums, .. }) => albums.as_slice(),
                    _ => &[],
                };
                let mut album = self
                    .album
                    .iter()
                    .chain(&self.albums)
                    .chain(
                        self.browse
                            .current()
                            .into_iter()
                            .flat_map(super::browse::Listing::albums),
                    )
                    .chain(discography)
                    .chain(search.appearances.get().into_iter().flatten())
                    .find(|a| a.id == id)?
                    .clone();
                album.song.clear();
                Some(Item::Album(album))
            }
            FavoriteKind::Artist => {
                let (name, cover_art) = match collection {
                    Some(Collection::Artist {
                        name, cover_art, ..
                    }) if self.presentation.page() == &Page::Artist(encoded.into()) => {
                        (name, cover_art)
                    }
                    _ => {
                        let artist = search
                            .artist_info
                            .get()?
                            .similar_artist
                            .iter()
                            .find(|a| a.id.as_deref() == Some(&id))?;
                        (&artist.name, &artist.cover_art)
                    }
                };
                Some(Item::Artist(NamedItem {
                    id,
                    name: name.clone(),
                    cover_art: cover_art.clone(),
                }))
            }
        }
    }

    pub(super) fn toggle_favorite(&mut self, uri: &str) {
        if let Some(saved) = self.presentation.navidrome_favorites.contains(uri)
            && let Some(item) = self.favorite_item(uri)
        {
            self.set_favorite(item, !saved);
        }
    }

    pub(super) fn retry_favorite(&mut self, uri: &str) {
        if let Some(failure) = self.presentation.navidrome_favorites.failures.get(uri) {
            self.set_favorite(failure.item.clone(), failure.desired);
        }
    }

    fn set_favorite(&mut self, item: Item, desired: bool) {
        if !self.demo && self.client.is_some() {
            if self.enqueue_sync(crate::navidrome::sync::Work::Favorite {
                item: Box::new(item.clone()),
                starred: desired,
            }) {
                self.presentation
                    .navidrome_favorites
                    .hold(item, desired, true);
            }
            return;
        }

        if self
            .presentation
            .navidrome_favorites
            .set(item.clone(), desired)
        {
            self.send_favorite(&item, desired);
        }
    }

    fn send_favorite(&mut self, item: &Item, starred: bool) {
        let (kind, id) = item.key();
        if let Some(client) = &self.client {
            self.backend.send(Request::SetFavorite {
                session: self.session,
                client: client.clone(),
                kind,
                id: id.to_owned(),
                starred,
            });
        } else if self.demo {
            self.favorite_event(Event::FavoriteWritten {
                session: self.session,
                kind,
                id: id.to_owned(),
                starred,
                result: Ok(()),
            });
        }
    }

    pub(super) fn refresh_favorites(&mut self) {
        let state = &mut self.presentation.navidrome_favorites;
        if state.loading
            || self
                .client
                .as_ref()
                .is_some_and(crate::navidrome::api::Client::is_offline)
        {
            return;
        }
        state.verify_at = None;
        if let Some(client) = &self.client {
            state.request += 1;
            state.loading = true;
            state.error = None;
            self.backend.send(Request::Favorites {
                session: self.session,
                request: state.request,
                client: client.clone(),
            });
        }
    }

    pub(super) fn poll_favorites(&mut self, host: &impl super::Host) {
        let state = &self.presentation.navidrome_favorites;
        if !state.loading
            && let Some(at) = state.verify_at
        {
            if at <= Instant::now() {
                self.refresh_favorites();
            } else {
                host.repaint_after(at.saturating_duration_since(Instant::now()));
            }
        }
    }

    pub(super) fn favorite_event(&mut self, event: Event) {
        let state = &mut self.presentation.navidrome_favorites;
        match event {
            Event::Favorites {
                session,
                request,
                result,
            } if session == self.session => {
                let save = result.is_ok() && request == state.request;
                state.received(request, result);
                if save && !self.demo {
                    let list = state.cached();
                    self.sync_command(crate::navidrome::sync::worker::Action::Favorites(list));
                }
            }
            Event::FavoriteWritten {
                session,
                kind,
                id,
                starred,
                result,
            } if session == self.session => {
                if let Some((item, desired)) = state.written(&kind.uri(&id), starred, result) {
                    self.send_favorite(&item, desired);
                }
            }
            _ => {}
        }
    }
}

#[cfg(feature = "navidrome-demo")]
impl App {
    pub(super) fn populate_demo_favorites(&mut self, on_favorites: bool, flags: &[&str]) {
        let mut list = Catalogue::default();
        let album = &self.albums[0];
        let state = &mut self.presentation.navidrome_favorites;
        if on_favorites {
            if flags.contains(&"loading") {
                state.loading = true;
                return;
            }
            if flags.contains(&"error") {
                state.error = Some("The server did not respond in time.".into());
                return;
            }
        }
        if !on_favorites || !flags.contains(&"empty") {
            let many = flags.contains(&"many-favorites");
            for song in album.song.iter().take(if many { usize::MAX } else { 2 }) {
                let mut song = song.clone();
                song.cover_art = self
                    .albums
                    .iter()
                    .find(|a| a.name == song.album)
                    .and_then(|a| a.cover_art.clone());
                list.song.push(song);
            }
            for album in self.albums.iter().take(if many { usize::MAX } else { 1 }) {
                let mut sleeve = album.clone();
                sleeve.song.clear();
                list.album.push(sleeve);
                if let Some(id) = &album.credits.artist_id
                    && !list.artist.iter().any(|artist| &artist.id == id)
                {
                    list.artist.push(NamedItem {
                        id: id.clone(),
                        name: album.artist.clone(),
                        cover_art: album.cover_art.clone(),
                    });
                }
            }
        }
        state.received(0, Ok(list));
        if flags.contains(&"write-error") {
            let item = Item::Song(album.song[2].clone());
            state.failures.insert(
                item.uri(),
                Failure {
                    item,
                    desired: true,
                    message: "Your account does not have permission for this operation.".into(),
                },
            );
        }
    }
}

#[cfg(test)]
mod tests;
