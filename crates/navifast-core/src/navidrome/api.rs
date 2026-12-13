//! Navidrome's public OpenSubsonic interface. Credentials never enter models.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use md5::{Digest, Md5};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::Sha256;

pub const PAGE_SIZE: usize = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoverSize {
    Thumbnail,
    Sleeve,
    Detail,
    Portrait,
    Original,
}

impl CoverSize {
    pub fn pixels(self) -> u32 {
        match self {
            Self::Thumbnail => 128,
            Self::Sleeve => 300,
            Self::Detail => 600,
            Self::Portrait => 1200,
            // Keep the display texture bounded; exported bytes retain the server image.
            Self::Original => 2048,
        }
    }
}

const MAX_JSON: usize = 16 * 1024 * 1024;

/// Older servers supply one artistId. OpenSubsonic can identify each credit.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ArtistCredits {
    pub artist_id: Option<String>,
    #[serde(default)]
    pub artists: Vec<ArtistCredit>,
}

impl ArtistCredits {
    fn artist_ids(&self) -> impl Iterator<Item = &str> {
        self.artists
            .iter()
            .filter_map(|artist| artist.id.as_deref())
            .filter(|id| !id.trim().is_empty())
    }

    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.artist_ids().chain(
            self.artist_id
                .as_deref()
                .filter(|id| !id.trim().is_empty() && self.artist_ids().next().is_none()),
        )
    }

    pub fn contains_id(&self, id: &str) -> bool {
        if self.artist_ids().next().is_some() {
            self.artist_ids().any(|credit| credit == id)
        } else {
            self.artist_id.as_deref() == Some(id)
        }
    }

    pub fn has_ids(&self) -> bool {
        self.artist_ids().next().is_some()
            || self
                .artist_id
                .as_deref()
                .is_some_and(|id| !id.trim().is_empty())
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ArtistCredit {
    pub cover_art: Option<String>,
    pub id: Option<String>,
    #[serde(default)]
    pub name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SongWire {
    id: String,
    #[serde(default)]
    play_count: Option<u64>,
    #[serde(default)]
    user_rating: Option<u8>,
    #[serde(default)]
    title: String,
    #[serde(default)]
    artist: String,
    #[serde(default)]
    artist_id: Option<String>,
    #[serde(default)]
    artists: Vec<ArtistCredit>,
    #[serde(default)]
    album_artists: Vec<ArtistCredit>,
    #[serde(default)]
    album: String,
    #[serde(default)]
    album_id: Option<String>,
    #[serde(default)]
    cover_art: Option<String>,
    #[serde(default)]
    duration: f64,
    #[serde(default)]
    suffix: String,
    #[serde(default)]
    size: Option<u64>,
    #[serde(default)]
    track: u32,
    #[serde(default)]
    disc_number: u32,
    #[serde(default)]
    bit_rate: Option<u32>,
    #[serde(default)]
    sampling_rate: Option<u32>,
    #[serde(default)]
    bit_depth: Option<u32>,
    #[serde(default)]
    channel_count: Option<u32>,
    #[serde(default)]
    replay_gain: Option<ReplayGain>,
}

impl From<SongWire> for Song {
    fn from(wire: SongWire) -> Self {
        Self {
            id: wire.id,
            play_count: wire.play_count,
            user_rating: wire.user_rating,
            title: wire.title,
            artist: wire.artist,
            credits: ArtistCredits {
                artist_id: wire.artist_id,
                artists: wire.artists,
            },
            album_artists: wire.album_artists,
            album: wire.album,
            album_id: wire.album_id,
            cover_art: wire.cover_art,
            duration: wire.duration,
            suffix: wire.suffix,
            size: wire.size,
            track: wire.track,
            disc_number: wire.disc_number,
            bit_rate: wire.bit_rate,
            sampling_rate: wire.sampling_rate,
            bit_depth: wire.bit_depth,
            channel_count: wire.channel_count,
            replay_gain: wire.replay_gain,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", from = "SongWire")]
pub struct Song {
    pub id: String,
    #[serde(default)]
    pub play_count: Option<u64>,
    #[serde(default)]
    pub user_rating: Option<u8>,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(flatten)]
    pub credits: ArtistCredits,
    #[serde(default)]
    pub album_artists: Vec<ArtistCredit>,
    #[serde(default)]
    pub album: String,
    #[serde(default)]
    pub album_id: Option<String>,
    #[serde(default)]
    pub cover_art: Option<String>,
    #[serde(default)]
    pub duration: f64,
    #[serde(default)]
    pub suffix: String,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default)]
    pub track: u32,
    #[serde(default)]
    pub disc_number: u32,
    #[serde(default)]
    pub bit_rate: Option<u32>,
    #[serde(default)]
    pub sampling_rate: Option<u32>,
    #[serde(default)]
    pub bit_depth: Option<u32>,
    #[serde(default)]
    pub channel_count: Option<u32>,
    #[serde(default)]
    pub replay_gain: Option<ReplayGain>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ReplayGain {
    pub track_gain: Option<f64>,
    pub album_gain: Option<f64>,
    pub track_peak: Option<f64>,
    pub album_peak: Option<f64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AlbumWire {
    id: String,
    #[serde(default)]
    user_rating: Option<u8>,
    #[serde(default)]
    name: String,
    #[serde(default)]
    artist: String,
    #[serde(default)]
    artist_id: Option<String>,
    #[serde(default)]
    artists: Vec<ArtistCredit>,
    #[serde(default)]
    cover_art: Option<String>,
    #[serde(default)]
    song_count: u32,
    #[serde(default)]
    release_types: Vec<String>,
    #[serde(default)]
    year: u32,
    #[serde(default)]
    song: Vec<Song>,
}

impl From<AlbumWire> for Album {
    fn from(wire: AlbumWire) -> Self {
        Self {
            id: wire.id,
            user_rating: wire.user_rating,
            name: wire.name,
            artist: wire.artist,
            credits: ArtistCredits {
                artist_id: wire.artist_id,
                artists: wire.artists,
            },
            cover_art: wire.cover_art,
            song_count: wire.song_count,
            release_types: wire.release_types,
            year: wire.year,
            song: wire.song,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", from = "AlbumWire")]
pub struct Album {
    pub id: String,
    #[serde(default)]
    pub user_rating: Option<u8>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub artist: String,
    #[serde(flatten)]
    pub credits: ArtistCredits,
    #[serde(default)]
    pub cover_art: Option<String>,
    #[serde(default)]
    pub song_count: u32,
    #[serde(default)]
    pub release_types: Vec<String>,
    #[serde(default)]
    pub year: u32,
    #[serde(default)]
    pub song: Vec<Song>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NamedItem {
    pub id: String,
    pub name: String,
    pub cover_art: Option<String>,
}

/// Server metadata, including Navidrome's per-account smart-playlist permissions.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Playlist {
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub cover_art: Option<String>,
    pub owner: Option<String>,
    pub readonly: Option<bool>,
    pub changed: Option<String>,
    #[serde(default, rename = "entry")]
    pub songs: Vec<Song>,
}

impl Playlist {
    pub fn writable(&self, username: &str) -> bool {
        self.readonly == Some(false)
            || (self.readonly.is_none() && self.owner.as_deref() == Some(username))
    }

    pub fn named(&self) -> NamedItem {
        NamedItem {
            id: self.id.clone(),
            name: self.name.clone(),
            cover_art: self.cover_art.clone(),
        }
    }

    pub fn metadata(&self) -> Self {
        Self {
            id: self.id.clone(),
            name: self.name.clone(),
            cover_art: self.cover_art.clone(),
            owner: self.owner.clone(),
            readonly: self.readonly,
            changed: self.changed.clone(),
            songs: Vec::new(),
        }
    }

    pub fn collection(self, username: &str) -> Collection {
        let writable = self.writable(username);
        Collection::Playlist {
            name: self.name,
            songs: self.songs,
            cover_art: self.cover_art,
            owner: self.owner,
            writable,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Catalogue {
    #[serde(default)]
    pub song: Vec<Song>,
    #[serde(default)]
    pub album: Vec<Album>,
    #[serde(default)]
    pub artist: Vec<NamedItem>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FavoriteKind {
    Song,
    Album,
    Artist,
}

impl FavoriteKind {
    fn parameter(self) -> &'static str {
        match self {
            Self::Song => "id",
            Self::Album => "albumId",
            Self::Artist => "artistId",
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum RequestError {
    #[error("This item is no longer available on the server.")]
    Missing,
    #[error("{0}")]
    Rejected(String),
    #[error("{0}")]
    Unconfirmed(String),
    #[error("{0}")]
    Unsent(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchPart {
    Catalogue,
    Playlists,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CollectionKind {
    Artist,
    Playlist,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistInfo {
    pub biography: Option<String>,
    #[serde(default)]
    pub similar_artist: Vec<ArtistCredit>,
}

pub enum Collection {
    Artist {
        name: String,
        cover_art: Option<String>,
        albums: Vec<Album>,
    },
    Playlist {
        name: String,
        songs: Vec<Song>,
        cover_art: Option<String>,
        owner: Option<String>,
        writable: bool,
    },
}

// Deliberately no Debug: both the secret and authenticated request URLs are sensitive.
#[derive(Clone)]
pub struct Client {
    offline: bool,
    base: reqwest::Url,
    username: String,
    password: Arc<String>,
    http: reqwest::Client,
    pub scope: String,
    extensions: Arc<tokio::sync::OnceCell<Vec<Extension>>>,
}

#[derive(Deserialize)]
struct Extension {
    name: String,
    versions: Vec<u32>,
}

pub fn server_url(value: &str) -> Result<reqwest::Url, String> {
    let mut url = reqwest::Url::parse(value.trim()).map_err(|_| {
        "Enter a complete server URL, for example https://music.example.com.".to_owned()
    })?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err("The server URL must use http:// or https://.".into());
    }
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(
            "Use the server's base URL without credentials, query parameters, or a fragment."
                .into(),
        );
    }
    let path = format!("{}/", url.path().trim_end_matches('/'));
    url.set_path(&path);
    Ok(url)
}

impl Client {
    pub fn new(
        server: &str,
        username: &str,
        password: String,
        proxy: &crate::settings::ProxyConfig,
    ) -> Result<Self, String> {
        Self::with_connection(server, username, password, proxy, false)
    }
    pub(crate) fn offline(
        server: &str,
        username: &str,
        proxy: &crate::settings::ProxyConfig,
    ) -> Result<Self, String> {
        Self::with_connection(server, username, String::new(), proxy, true)
    }
    pub fn is_offline(&self) -> bool {
        self.offline
    }
    fn with_connection(
        server: &str,
        username: &str,
        password: String,
        proxy: &crate::settings::ProxyConfig,
        offline: bool,
    ) -> Result<Self, String> {
        let base = server_url(server)?;
        if username.trim().is_empty() || (!offline && password.is_empty()) {
            return Err("Enter your Navidrome username and password.".into());
        }
        let username = username.trim().to_owned();
        let scope = format!(
            "{:x}",
            Sha256::digest(format!("{}\0{username}", base.as_str()))
        );
        Ok(Self {
            offline,
            base,
            username,
            password: Arc::new(password),
            http: crate::http::client_builder(proxy)?
                .connect_timeout(Duration::from_secs(8))
                .timeout(Duration::from_secs(30))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .map_err(network_error)?,
            scope,
            extensions: Arc::new(tokio::sync::OnceCell::new()),
        })
    }

    pub fn base_url(&self) -> &str {
        self.base.as_str()
    }

    pub fn username(&self) -> &str {
        &self.username
    }

    pub(super) fn saved_login(&self) -> crate::credentials::NavidromePassword {
        crate::credentials::NavidromePassword {
            server: self.base_url().into(),
            username: self.username.clone(),
            password: self.password.as_ref().clone(),
        }
    }

    pub(super) fn url(&self, endpoint: &str, params: &[(&str, String)]) -> reqwest::Url {
        let mut url = self
            .base
            .join(&format!("rest/{endpoint}.view"))
            .expect("constant API path");
        let salt = format!("{:032x}", rand::random::<u128>());
        let token = format!("{:x}", Md5::digest(format!("{}{salt}", self.password)));
        url.query_pairs_mut()
            .append_pair("u", &self.username)
            .append_pair("t", &token)
            .append_pair("s", &salt)
            .append_pair("v", "1.16.1")
            .append_pair("c", "Navifast")
            .append_pair("f", "json")
            .extend_pairs(params.iter().map(|(k, v)| (*k, v.as_str())));
        url
    }

    async fn request(
        &self,
        endpoint: &str,
        params: &[(&str, String)],
    ) -> Result<serde_json::Value, String> {
        self.checked_request(endpoint, params)
            .await
            .map_err(|error| error.to_string())
    }

    pub(super) async fn checked_request(
        &self,
        endpoint: &str,
        params: &[(&str, String)],
    ) -> Result<serde_json::Value, RequestError> {
        self.checked_response(self.http.get(self.url(endpoint, params)))
            .await
    }

    pub(super) async fn checked_post(
        &self,
        endpoint: &str,
        params: &[(&str, String)],
        body: &serde_json::Value,
    ) -> Result<serde_json::Value, RequestError> {
        self.checked_response(self.http.post(self.url(endpoint, params)).json(body))
            .await
    }

    async fn checked_response_bytes(
        &self,
        request: reqwest::RequestBuilder,
    ) -> Result<Vec<u8>, RequestError> {
        if self.offline {
            return Err(RequestError::Unsent(
                "Working offline. Reconnect to use your server.".into(),
            ));
        }
        let mut response = request
            .send()
            .await
            .map_err(|error| {
                if error.is_connect() {
                    RequestError::Unsent(network_error(error))
                } else {
                    RequestError::Unconfirmed(network_error(error))
                }
            })?
            .error_for_status()
            .map_err(|error| {
                if error
                    .status()
                    .is_some_and(|status| status.is_client_error())
                {
                    RequestError::Rejected(network_error(error))
                } else {
                    RequestError::Unconfirmed(network_error(error))
                }
            })?;
        if response.status().is_redirection() {
            return Err(RequestError::Unconfirmed(
                "The request was redirected. Use your server's final URL.".into(),
            ));
        }
        let capacity = response
            .content_length()
            .map_or(0, |n| (n as usize).min(MAX_JSON));
        let mut bytes = Vec::with_capacity(capacity);
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|error| RequestError::Unconfirmed(network_error(error)))?
        {
            if bytes.len() + chunk.len() > MAX_JSON {
                return Err(RequestError::Unconfirmed(
                    "The server response is too large.".into(),
                ));
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }

    async fn checked_response(
        &self,
        request: reqwest::RequestBuilder,
    ) -> Result<serde_json::Value, RequestError> {
        let bytes = self.checked_response_bytes(request).await?;
        envelope(&bytes)
    }

    /// Deserialize a Subsonic response directly from UTF-8 bytes without building
    /// an intermediate `serde_json::Value` DOM or cloning response subtrees.
    pub(super) async fn checked_request_typed<T: SubsonicBody>(
        &self,
        endpoint: &str,
        params: &[(&str, String)],
    ) -> Result<T, RequestError> {
        let bytes = self
            .checked_response_bytes(self.http.get(self.url(endpoint, params)))
            .await?;
        #[derive(Deserialize)]
        struct Outer<B> {
            #[serde(rename = "subsonic-response")]
            response: Option<B>,
        }
        match serde_json::from_slice::<Outer<T>>(&bytes) {
            Ok(Outer {
                response: Some(body),
            }) => {
                check_status(body.status(), body.error_code())?;
                Ok(body)
            }
            _ => {
                // Fall back to the generic envelope check to preserve exact protocol error messages.
                envelope(&bytes)?;
                Err(RequestError::Unconfirmed(
                    "The server returned unexpected music metadata.".into(),
                ))
            }
        }
    }

    /// Discover once per authenticated client; canceled/failed requests may retry.
    pub async fn supports_extension(&self, name: &str, version: u32) -> Result<bool, String> {
        let extensions = self
            .extensions
            .get_or_try_init(|| async {
                match self.checked_request("getOpenSubsonicExtensions", &[]).await {
                    Ok(body) => serde_json::from_value::<Vec<Extension>>(
                        body["openSubsonicExtensions"].clone(),
                    )
                    .map_err(|_| "The server returned invalid extension information.".to_owned()),
                    // Legacy Subsonic servers can reject an unknown endpoint.
                    Err(RequestError::Rejected(_) | RequestError::Missing) => Ok(Vec::new()),
                    Err(error) => Err(error.to_string()),
                }
            })
            .await?;
        Ok(extensions
            .iter()
            .any(|extension| extension.name == name && extension.versions.contains(&version)))
    }

    pub async fn ping(&self) -> Result<(), String> {
        self.request("ping", &[]).await.map(|_| ())
    }

    pub async fn albums(&self, offset: usize, newest: bool) -> Result<Vec<Album>, String> {
        self.album_list(
            offset,
            if newest {
                super::albums::Order::Newest
            } else {
                super::albums::Order::Name
            },
        )
        .await
    }

    pub async fn album(&self, id: &str) -> Result<Album, String> {
        #[derive(Deserialize)]
        struct Body {
            status: Option<String>,
            error: Option<SubsonicError>,
            album: Option<Album>,
        }
        impl SubsonicBody for Body {
            fn status(&self) -> Option<&str> {
                self.status.as_deref()
            }
            fn error_code(&self) -> Option<u64> {
                self.error.as_ref().and_then(|e| e.code)
            }
        }
        let body: Body = self
            .checked_request_typed("getAlbum", &[("id", id.into())])
            .await
            .map_err(|e| e.to_string())?;
        body.album
            .ok_or_else(|| "The server returned no album.".into())
    }

    /// Only a protocol-level missing item can remove a saved queue row.
    pub async fn song(&self, id: &str) -> Result<Option<Song>, String> {
        #[derive(Deserialize)]
        struct Body {
            status: Option<String>,
            error: Option<SubsonicError>,
            song: Option<Song>,
        }
        impl SubsonicBody for Body {
            fn status(&self) -> Option<&str> {
                self.status.as_deref()
            }
            fn error_code(&self) -> Option<u64> {
                self.error.as_ref().and_then(|e| e.code)
            }
        }
        match self
            .checked_request_typed::<Body>("getSong", &[("id", id.into())])
            .await
        {
            Ok(body) => {
                let song = body
                    .song
                    .ok_or_else(|| "The server returned an invalid song.".to_owned())?;
                if song.id != id || !song.duration.is_finite() || song.duration < 0.0 {
                    return Err("The server returned an invalid song.".into());
                }
                Ok(Some(song))
            }
            Err(RequestError::Missing) => Ok(None),
            Err(RequestError::Unconfirmed(msg))
                if msg == "The server returned unexpected music metadata." =>
            {
                Err("The server returned an invalid song.".into())
            }
            Err(error) => Err(error.to_string()),
        }
    }

    pub async fn favorites(&self) -> Result<Catalogue, String> {
        #[derive(Deserialize)]
        struct Body {
            status: Option<String>,
            error: Option<SubsonicError>,
            starred2: Option<Catalogue>,
        }
        impl SubsonicBody for Body {
            fn status(&self) -> Option<&str> {
                self.status.as_deref()
            }
            fn error_code(&self) -> Option<u64> {
                self.error.as_ref().and_then(|e| e.code)
            }
        }
        let body: Body = self
            .checked_request_typed("getStarred2", &[])
            .await
            .map_err(|e| e.to_string())?;
        body.starred2
            .ok_or_else(|| "The server returned no favorites list.".into())
    }

    pub async fn set_favorite(
        &self,
        kind: FavoriteKind,
        id: &str,
        starred: bool,
    ) -> Result<(), RequestError> {
        self.checked_request(
            if starred { "star" } else { "unstar" },
            &[(kind.parameter(), id.into())],
        )
        .await
        .map(|_| ())
    }

    pub async fn search(&self, query: &str) -> Result<Catalogue, String> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Body {
            status: Option<String>,
            error: Option<SubsonicError>,
            search_result3: Option<Catalogue>,
        }
        impl SubsonicBody for Body {
            fn status(&self) -> Option<&str> {
                self.status.as_deref()
            }
            fn error_code(&self) -> Option<u64> {
                self.error.as_ref().and_then(|e| e.code)
            }
        }
        let body: Body = self
            .checked_request_typed("search3", &[("query", query.into())])
            .await
            .map_err(|e| e.to_string())?;
        body.search_result3
            .ok_or_else(|| "The server returned no search results object.".into())
    }

    pub async fn matching_playlists(&self, query: &str) -> Result<Vec<NamedItem>, String> {
        let needle = query.to_lowercase();
        Ok(self
            .playlists()
            .await?
            .into_iter()
            .filter(|item| item.name.to_lowercase().contains(&needle))
            .collect())
    }

    pub async fn playlists(&self) -> Result<Vec<NamedItem>, String> {
        Ok(self
            .playlist_destinations()
            .await?
            .iter()
            .map(Playlist::named)
            .collect())
    }

    pub async fn playlist_destinations(&self) -> Result<Vec<Playlist>, String> {
        #[derive(Deserialize)]
        struct Playlists {
            #[serde(default)]
            playlist: Vec<Playlist>,
        }
        #[derive(Deserialize)]
        struct Body {
            status: Option<String>,
            error: Option<SubsonicError>,
            playlists: Option<Playlists>,
        }
        impl SubsonicBody for Body {
            fn status(&self) -> Option<&str> {
                self.status.as_deref()
            }
            fn error_code(&self) -> Option<u64> {
                self.error.as_ref().and_then(|e| e.code)
            }
        }
        let body: Body = self
            .checked_request_typed("getPlaylists", &[])
            .await
            .map_err(|e| e.to_string())?;
        Ok(body
            .playlists
            .ok_or("The server returned no playlist list.")?
            .playlist)
    }

    pub async fn playlist(&self, id: &str) -> Result<Playlist, String> {
        #[derive(Deserialize)]
        struct Body {
            status: Option<String>,
            error: Option<SubsonicError>,
            playlist: Option<Playlist>,
        }
        impl SubsonicBody for Body {
            fn status(&self) -> Option<&str> {
                self.status.as_deref()
            }
            fn error_code(&self) -> Option<u64> {
                self.error.as_ref().and_then(|e| e.code)
            }
        }
        let body: Body = self
            .checked_request_typed("getPlaylist", &[("id", id.into())])
            .await
            .map_err(|e| e.to_string())?;
        let mut playlist = body.playlist.ok_or("The server returned no playlist.")?;
        playlist.id = id.into();
        Ok(playlist)
    }

    pub async fn collection(&self, kind: CollectionKind, id: &str) -> Result<Collection, String> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Artist {
            name: String,
            cover_art: Option<String>,
            #[serde(default)]
            album: Vec<Album>,
        }
        #[derive(Deserialize)]
        struct ArtistBody {
            status: Option<String>,
            error: Option<SubsonicError>,
            artist: Option<Artist>,
        }
        impl SubsonicBody for ArtistBody {
            fn status(&self) -> Option<&str> {
                self.status.as_deref()
            }
            fn error_code(&self) -> Option<u64> {
                self.error.as_ref().and_then(|e| e.code)
            }
        }
        match kind {
            CollectionKind::Artist => {
                let body: ArtistBody = self
                    .checked_request_typed("getArtist", &[("id", id.into())])
                    .await
                    .map_err(|e| e.to_string())?;
                let Artist {
                    name,
                    cover_art,
                    album,
                } = body.artist.ok_or("The server returned no collection.")?;
                Ok(Collection::Artist {
                    name,
                    albums: album,
                    cover_art,
                })
            }
            CollectionKind::Playlist => {
                let playlist = self.playlist(id).await?;
                Ok(playlist.collection(&self.username))
            }
        }
    }

    /// Credits may omit artwork. Resolve the server's opaque ID without retaining
    /// an artist's discography or fetching external image URLs.
    pub async fn artist_cover(&self, id: &str) -> Result<Option<String>, String> {
        let body = self.request("getArtist", &[("id", id.into())]).await?;
        let artist = body
            .get("artist")
            .filter(|value| value.is_object())
            .ok_or("The server returned no artist.")?;
        decode(artist.get("coverArt").cloned().unwrap_or_default())
    }

    /// Look up guest performances when getArtist returns only album-artist releases.
    /// A search hit supplies candidates. Only a matching performer ID establishes a credit.
    pub async fn appearances(
        &self,
        id: &str,
        name: &str,
        mut known: HashSet<String>,
    ) -> Result<Vec<Album>, String> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Track {
            id: String,
            #[serde(default)]
            artist_id: Option<String>,
            #[serde(default)]
            artists: Vec<ArtistCredit>,
            album_id: Option<String>,
            #[serde(default)]
            album: String,
            #[serde(default)]
            album_artists: Vec<ArtistCredit>,
            cover_art: Option<String>,
        }
        #[derive(Deserialize)]
        struct Results {
            #[serde(default)]
            song: Vec<Track>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Body {
            status: Option<String>,
            error: Option<SubsonicError>,
            search_result3: Option<Results>,
        }
        impl SubsonicBody for Body {
            fn status(&self) -> Option<&str> {
                self.status.as_deref()
            }
            fn error_code(&self) -> Option<u64> {
                self.error.as_ref().and_then(|e| e.code)
            }
        }
        const MAX_APPEARANCE_PAGES: usize = 20;
        let mut releases = Vec::new();
        let mut offset = 0;
        let mut page_starts = HashSet::new();
        for _ in 0..MAX_APPEARANCE_PAGES {
            let body: Body = self
                .checked_request_typed(
                    "search3",
                    &[
                        ("query", name.into()),
                        ("songCount", PAGE_SIZE.to_string()),
                        ("songOffset", offset.to_string()),
                        ("artistCount", "0".into()),
                        ("albumCount", "0".into()),
                    ],
                )
                .await
                .map_err(|e| e.to_string())?;
            let results = body
                .search_result3
                .ok_or("The server returned no search results object.")?;
            let count = results.song.len();
            let Some(first) = results.song.first() else {
                break;
            };
            if !page_starts.insert(first.id.clone()) {
                break;
            }
            for track in results.song {
                let credits = ArtistCredits {
                    artist_id: track.artist_id,
                    artists: track.artists,
                };
                let Some(album_id) = track.album_id else {
                    continue;
                };
                if album_id.trim().is_empty()
                    || track.album.trim().is_empty()
                    || !credits.contains_id(id)
                    || track
                        .album_artists
                        .iter()
                        .any(|a| a.id.as_deref() == Some(id))
                    || !known.insert(album_id.clone())
                {
                    continue;
                }
                let artist = track
                    .album_artists
                    .iter()
                    .map(|a| a.name.as_str())
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(", ");
                releases.push(Album {
                    id: album_id,
                    name: track.album,
                    artist,
                    cover_art: track.cover_art,
                    ..Default::default()
                });
            }
            if count < PAGE_SIZE {
                break;
            }
            offset += count;
        }
        Ok(releases)
    }

    pub async fn artist_info(&self, id: &str) -> Result<ArtistInfo, String> {
        let body = self
            .request(
                "getArtistInfo2",
                &[("id", id.into()), ("includeNotPresent", "false".into())],
            )
            .await?;
        let mut info: ArtistInfo = decode(
            body.get("artistInfo2")
                .cloned()
                .ok_or("The server returned no artist information.")?,
        )?;
        info.biography = info
            .biography
            .map(|bio| crate::util::strip_html(&bio))
            .filter(|bio| !bio.trim().is_empty());
        // Some servers include unmatched Last.fm recommendations with the
        // Subsonic sentinel -1 even when only library artists were requested.
        let mut seen = HashSet::new();
        info.similar_artist.retain(|artist| {
            !artist.name.trim().is_empty()
                && artist.id.as_deref().is_some_and(|other| {
                    !other.trim().is_empty()
                        && other != "-1"
                        && other != id
                        && seen.insert(other.to_owned())
                })
        });
        Ok(info)
    }

    pub async fn cover(&self, id: &str, size: CoverSize) -> Result<Vec<u8>, String> {
        if self.offline {
            return Err("Artwork is unavailable offline.".into());
        }
        let mut params = vec![("id", id.into())];
        if size != CoverSize::Original {
            params.push(("size", size.pixels().to_string()));
        }
        let mut response = self
            .http
            .get(self.url("getCoverArt", &params))
            .send()
            .await
            .map_err(network_error)?
            .error_for_status()
            .map_err(network_error)?;
        const MAX_COVER: usize = 8 * 1024 * 1024;
        let capacity = response
            .content_length()
            .map_or(0, |n| (n as usize).min(MAX_COVER));
        let mut bytes = Vec::with_capacity(capacity);
        while let Some(chunk) = response.chunk().await.map_err(network_error)? {
            if bytes.len() + chunk.len() > MAX_COVER {
                return Err("Artwork is too large.".into());
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }

    pub(crate) async fn download_allowed(&self) -> Result<bool, String> {
        let body = self
            .request("getUser", &[("username", self.username.clone())])
            .await?;
        let user = &body["user"];
        if user["username"].as_str() != Some(self.username()) {
            return Err("The server did not confirm this account's download permission.".into());
        }
        match &user["downloadRole"] {
            serde_json::Value::Bool(allowed) => Ok(*allowed),
            serde_json::Value::String(value) if value == "true" => Ok(true),
            serde_json::Value::String(value) if value == "false" => Ok(false),
            _ => Err("The server did not report download permission.".into()),
        }
    }

    pub(crate) async fn download_response(
        &self,
        http: &reqwest::Client,
        id: &str,
    ) -> Result<reqwest::Response, String> {
        if self.offline {
            return Err("Reconnect to download music.".into());
        }
        let response = http
            .get(self.url("download", &[("id", id.into())]))
            .send()
            .await
            .map_err(network_error)?
            .error_for_status()
            .map_err(network_error)?;
        if response.status() != reqwest::StatusCode::OK {
            return Err("The server did not return a complete download.".into());
        }
        let kind = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default();
        if kind.contains("xml") || kind.contains("json") || kind.contains("html") {
            return Err("The server refused the download or the song is unavailable.".into());
        }
        Ok(response)
    }

    pub(super) fn stream_url(&self, id: &str) -> reqwest::Url {
        self.url("stream", &[("id", id.into()), ("format", "raw".into())])
    }

    pub(super) fn stream_client(
        proxy: &crate::settings::ProxyConfig,
    ) -> Result<reqwest::blocking::Client, String> {
        crate::http::blocking_builder(proxy)?
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(15))
            // A redirected stream must not forward the credential-bearing URL.
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(network_error)
    }
}

pub(super) fn decode<T: DeserializeOwned>(value: serde_json::Value) -> Result<T, String> {
    serde_json::from_value(value)
        .map_err(|_| "The server returned unexpected music metadata.".into())
}

pub(super) fn network_error(error: reqwest::Error) -> String {
    if error.is_timeout() {
        "The server did not respond in time. Check the connection and try again.".into()
    } else if error
        .status()
        .is_some_and(|status| matches!(status.as_u16(), 401 | 403))
    {
        "Access was denied. Check your server address and credentials.".into()
    } else {
        format!("Could not reach the server: {}", error.without_url())
    }
}

#[derive(Deserialize)]
pub(super) struct SubsonicError {
    pub(super) code: Option<u64>,
}

pub(super) trait SubsonicBody: DeserializeOwned {
    fn status(&self) -> Option<&str>;
    fn error_code(&self) -> Option<u64>;
}

fn check_status(status: Option<&str>, error_code: Option<u64>) -> Result<(), RequestError> {
    match status {
        Some("ok") => Ok(()),
        Some("failed") if error_code == Some(70) => Err(RequestError::Missing),
        Some("failed") => Err(RequestError::Rejected(
            match error_code {
                Some(40..=44) => "Sign-in failed. Check your Navidrome username and password.",
                Some(50) => "Your account does not have permission for this operation.",
                _ => "The server could not complete this request.",
            }
            .into(),
        )),
        _ => Err(RequestError::Unconfirmed(
            "The server returned an invalid response status.".into(),
        )),
    }
}

fn envelope(bytes: &[u8]) -> Result<serde_json::Value, RequestError> {
    let mut json: serde_json::Value = serde_json::from_slice(bytes)
        .map_err(|_| RequestError::Unconfirmed("The address did not return a Subsonic response. Check the server URL and reverse proxy.".into()))?;
    let body = json
        .as_object_mut()
        .and_then(|map| map.remove("subsonic-response"))
        .ok_or_else(|| {
            RequestError::Unconfirmed("This server did not return a Subsonic response.".into())
        })?;
    check_status(
        body.get("status").and_then(|v| v.as_str()),
        body.pointer("/error/code").and_then(|v| v.as_u64()),
    )?;
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn artist_cover_uses_only_the_servers_opaque_cover_id() {
        use crate::navidrome::test_server::{Server, response};
        let server = Server::spawn(|request| {
            let url = reqwest::Url::parse(&format!(
                "http://localhost{}",
                request.split_whitespace().nth(1).unwrap()
            ))
            .unwrap();
            assert_eq!(url.path(), "/rest/getArtist.view");
            let id = url
                .query_pairs()
                .find(|(key, _)| key == "id")
                .unwrap()
                .1
                .into_owned();
            let artist = match id.as_str() {
                "photo" => {
                    serde_json::json!({"coverArt": "portrait:/λ", "album": [{"id": "unneeded"}]})
                }
                "none" => {
                    serde_json::json!({"artistImageUrl": "https://external.example/photo.png"})
                }
                _ => serde_json::json!({"coverArt": 42}),
            };
            response(
                "200 OK",
                "Content-Type: application/json\r\n",
                &serde_json::to_vec(
                    &serde_json::json!({"subsonic-response": {"status": "ok", "artist": artist}}),
                )
                .unwrap(),
            )
        });
        let client = Client::new(
            &server.url,
            "listener",
            "dummy".into(),
            &crate::settings::ProxyConfig::Off,
        )
        .unwrap();
        assert_eq!(
            client.artist_cover("photo").await.unwrap().as_deref(),
            Some("portrait:/λ")
        );
        assert!(client.artist_cover("none").await.unwrap().is_none());
        assert!(client.artist_cover("invalid").await.is_err());
    }

    #[tokio::test]
    async fn artwork_original_omits_resize_and_preserves_binary_bytes() {
        use crate::navidrome::test_server::{Server, response};
        let server = Server::spawn(|request| {
            let url = reqwest::Url::parse(&format!(
                "http://localhost{}",
                request.split_whitespace().nth(1).unwrap()
            ))
            .unwrap();
            let query: std::collections::HashMap<_, _> = url.query_pairs().collect();
            assert_eq!(url.path(), "/rest/getCoverArt.view");
            match query["id"].as_ref() {
                "original:/λ" => assert!(!query.contains_key("size")),
                "thumbnail" => assert_eq!(query["size"], "128"),
                "sleeve" => assert_eq!(query["size"], "300"),
                "detail" => assert_eq!(query["size"], "600"),
                _ => assert_eq!(query["size"], "1200"),
            }
            response("200 OK", "Content-Type: image/png\r\n", b"binary bytes")
        });
        let client = Client::new(
            &server.url,
            "listener",
            "dummy".into(),
            &crate::settings::ProxyConfig::Off,
        )
        .unwrap();
        for (id, size) in [
            ("original:/λ", CoverSize::Original),
            ("thumbnail", CoverSize::Thumbnail),
            ("sleeve", CoverSize::Sleeve),
            ("detail", CoverSize::Detail),
            ("portrait", CoverSize::Portrait),
        ] {
            assert_eq!(client.cover(id, size).await.unwrap(), b"binary bytes");
        }
    }

    #[tokio::test]
    async fn favorites_decode_all_groups_and_write_only_the_entity_parameter() {
        use crate::navidrome::test_server::{Server, response};
        let server = Server::spawn(|request| {
            let url = reqwest::Url::parse(&format!(
                "http://localhost{}",
                request.split_whitespace().nth(1).unwrap()
            ))
            .unwrap();
            let body = match url.path() {
                "/rest/getStarred2.view" => serde_json::json!({"status":"ok","starred2":{
                    "song":[{"id":"s:/α","title":"Song","userRating":1}],
                    "album":[{"id":"a:/α","name":"Album"}], "artist":[{"id":"r:/α","name":"Artist","coverArt":"portrait:/α"}]
                }}),
                "/rest/star.view" | "/rest/unstar.view" => {
                    let params: Vec<_> = url
                        .query_pairs()
                        .filter(|(key, _)| {
                            !matches!(key.as_ref(), "u" | "s" | "t" | "c" | "v" | "f")
                        })
                        .collect();
                    assert_eq!(params.len(), 1);
                    let (key, id) = &params[0];
                    assert!(matches!(
                        (key.as_ref(), id.as_ref()),
                        ("id", "s:/α") | ("albumId", "a:/α") | ("artistId", "r:/α")
                    ));
                    serde_json::json!({"status":"ok"})
                }
                other => panic!("Unexpected endpoint {other}"),
            };
            response(
                "200 OK",
                "",
                &serde_json::to_vec(&serde_json::json!({"subsonic-response":body})).unwrap(),
            )
        });
        let client = Client::new(
            &server.url,
            "test",
            "dummy".into(),
            &crate::settings::ProxyConfig::Off,
        )
        .unwrap();
        let list = client.favorites().await.unwrap();
        assert_eq!(list.song[0].title, "Song");
        assert_eq!(list.album[0].name, "Album");
        assert_eq!(list.artist[0].name, "Artist");
        assert_eq!(list.artist[0].cover_art.as_deref(), Some("portrait:/α"));
        assert!(list.album[0].cover_art.is_none());
        for (kind, id) in [
            (FavoriteKind::Song, &list.song[0].id),
            (FavoriteKind::Album, &list.album[0].id),
            (FavoriteKind::Artist, &list.artist[0].id),
        ] {
            for starred in [true, false] {
                client.set_favorite(kind, id, starred).await.unwrap();
            }
        }
    }

    #[test]
    fn base_paths_and_opaque_ids_survive_url_encoding() {
        let client = Client::new(
            "https://example.com/music",
            "alice",
            "secret".into(),
            &crate::settings::ProxyConfig::Off,
        )
        .unwrap();
        let url = client.url("getAlbum", &[("id", "a/b&c".into())]);
        assert_eq!(url.path(), "/music/rest/getAlbum.view");
        let query: std::collections::HashMap<_, _> = url.query_pairs().collect();
        assert_eq!(query["id"], "a/b&c");
        assert!(!url.as_str().contains("secret"));
        assert!(!query.contains_key("p"));
        assert_eq!(
            query["t"],
            format!("{:x}", Md5::digest(format!("secret{}", query["s"])))
        );
        assert_ne!(url, client.url("getAlbum", &[("id", "a/b&c".into())]));
    }

    #[test]
    fn credentials_and_query_strings_are_rejected_in_base_urls() {
        for url in [
            "file:///music",
            "https://user:secret@example.com",
            "https://example.com?token=secret",
            "https://example.com/#/album",
        ] {
            assert!(server_url(url).is_err());
        }
    }

    #[test]
    fn protocol_failures_are_errors_even_with_http_success_and_never_echo_server_secrets() {
        let result = envelope(
            br#"{"subsonic-response":{"status":"failed","error":{"code":40,"message":"secret"}}}"#,
        );
        let error = result.unwrap_err().to_string();
        assert!(error.contains("Sign-in failed"));
        assert!(!error.contains("secret"));
        assert!(envelope(b"<html>login</html>").is_err());
    }

    #[test]
    fn identity_is_scoped_to_server_and_account() {
        let make = |url, user| {
            Client::new(
                url,
                user,
                "secret".into(),
                &crate::settings::ProxyConfig::Off,
            )
            .unwrap()
        };
        assert_eq!(
            make("https://example.com/music", "a").scope,
            make("https://example.com/music/", "a").scope
        );
        assert_ne!(
            make("https://example.com", "a").scope,
            make("https://example.com", "b").scope
        );
        assert_ne!(
            make("https://example.com", "a").scope,
            make("https://other.com", "a").scope
        );
    }
    #[test]
    fn real_http_auth_pagination_and_failure_responses() {
        use crate::navidrome::test_server::{Server, response};
        let server = Server::spawn(|request| {
            let target = request.split_whitespace().nth(1).unwrap();
            let url = reqwest::Url::parse(&format!("http://localhost{target}")).unwrap();
            let q: std::collections::HashMap<_, _> = url.query_pairs().collect();
            assert_eq!(q["u"], "alice");
            assert_eq!(
                q["t"],
                format!("{:x}", Md5::digest(format!("secret{}", q["s"])))
            );
            assert!(!q.contains_key("p"));
            let body = if url.path().ends_with("ping.view") {
                serde_json::json!({"subsonic-response":{"status":"ok"}})
            } else if url.path().ends_with("getAlbumList2.view") {
                assert_eq!(q["offset"], "60");
                assert_eq!(q["size"], "60");
                assert_eq!(q["type"], "alphabeticalByName");
                serde_json::json!({"subsonic-response":{"status":"ok", "albumList2":{"album":[{"id":"a/b", "name":"Album"}]}}})
            } else {
                serde_json::json!({"subsonic-response":{"status":"failed", "error":{"code":40,"message":"secret must not be echoed"}}})
            };
            response(
                "200 OK",
                "Content-Type: application/json\r\n",
                body.to_string().as_bytes(),
            )
        });
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let client = Client::new(
                &format!("{}/music", server.url),
                "alice",
                "secret".into(),
                &crate::settings::ProxyConfig::Off,
            )
            .unwrap();
            client.ping().await.unwrap();
            assert_eq!(client.albums(60, false).await.unwrap()[0].id, "a/b");
            let error = client.album("missing").await.unwrap_err();
            assert!(error.contains("Sign-in failed"));
            assert!(!error.contains("secret"));
        });
    }
    #[tokio::test]
    async fn appearances_page_past_name_matches_and_deduplicate_album_ids() {
        use crate::navidrome::test_server::{Server, response};
        let server = Server::spawn(|request| {
            assert!(
                request.starts_with("GET /rest/search3.view?")
                    && request.contains("artistCount=0")
                    && request.contains("albumCount=0")
            );
            let songs = if request.contains("songOffset=0&") {
                (0..PAGE_SIZE).map(|i| serde_json::json!({"id":i.to_string(),"artistId":"namesake","artist":"Twin","album":"Wrong album","albumId":"wrong"})).collect()
            } else {
                assert!(request.contains(&format!("songOffset={PAGE_SIZE}")));
                vec![
                    serde_json::json!({"id":"a","artists":[{"id":"guest"}],"albumId":"own","album":"Own"}),
                    serde_json::json!({"id":"b","artists":[{"id":"guest"}],"albumArtists":[{"id":"guest"}],"albumId":"co","album":"Joint"}),
                    serde_json::json!({"id":"c","artists":[{"id":"first"},{"id":"guest"}],"albumArtists":[{"id":"first","name":"Performer"}],"albumId":"other:/α","album":"Other","coverArt":"art"}),
                    serde_json::json!({"id":"d","artistId":"guest","albumId":"other:/α","album":"Other"}),
                    serde_json::json!({"id":"e","title":"A song feat. Twin","albumId":"wrong","album":"Wrong"}),
                    serde_json::json!({"id":"f","artistId":"guest","artists":[{"id":"namesake"}],"albumId":"legacy-mismatch","album":"Wrong"}),
                ]
            };
            let data = serde_json::json!({"subsonic-response":{"status":"ok","searchResult3":{"song":songs}}});
            response("200 OK", "", data.to_string().as_bytes())
        });
        let client = Client::new(
            &server.url,
            "listener",
            "dummy".into(),
            &crate::settings::ProxyConfig::Off,
        )
        .unwrap();
        let albums = client
            .appearances("guest", "Twin", HashSet::from(["own".into()]))
            .await
            .unwrap();
        assert_eq!(albums.len(), 1);
        assert_eq!(albums[0].id, "other:/α");
        assert_eq!(albums[0].artist, "Performer");
        assert_eq!(albums[0].cover_art.as_deref(), Some("art"));
    }
}
