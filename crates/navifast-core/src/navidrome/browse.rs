//! Paged OpenSubsonic enumeration. Genre strings are opaque server values.
//! Artists and genres arrive whole: getArtists and getGenres have no paging.
use super::api::{Album, Client, PAGE_SIZE, Song, decode};
use serde::Deserialize;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Query {
    Albums(super::albums::Order),
    Songs,
    Artists,
    Genres,
    GenreSongs(String),
    GenreAlbums(String),
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Genre {
    pub value: String,
    #[serde(default)]
    pub song_count: u32,
    #[serde(default)]
    pub album_count: u32,
}

/// One entry of getArtists' alphabetical index.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Artist {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub cover_art: Option<String>,
    #[serde(default)]
    pub album_count: u32,
}

pub enum Items {
    Songs(Vec<Song>),
    Albums(Vec<Album>),
    Artists(Vec<Artist>),
    Genres(Vec<Genre>),
}

impl Items {
    pub fn len(&self) -> usize {
        match self {
            Self::Songs(items) => items.len(),
            Self::Albums(items) => items.len(),
            Self::Artists(items) => items.len(),
            Self::Genres(items) => items.len(),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Client {
    /// Flatten the server's index groups, keeping its order (by name, ignoring
    /// leading articles).
    async fn artists(&self) -> Result<Vec<Artist>, String> {
        #[derive(Deserialize)]
        struct Index {
            #[serde(default)]
            artist: Vec<Artist>,
        }
        #[derive(Deserialize)]
        struct Indexes {
            #[serde(default)]
            index: Vec<Index>,
        }
        #[derive(Deserialize)]
        struct Body {
            status: Option<String>,
            error: Option<super::api::SubsonicError>,
            artists: Option<Indexes>,
        }
        impl super::api::SubsonicBody for Body {
            fn status(&self) -> Option<&str> {
                self.status.as_deref()
            }
            fn error_code(&self) -> Option<u64> {
                self.error.as_ref().and_then(|e| e.code)
            }
        }
        let body: Body = self
            .checked_request_typed("getArtists", &[])
            .await
            .map_err(|e| e.to_string())?;
        let indexes = body
            .artists
            .ok_or("The server returned no library results object.")?;
        let artists: Vec<_> = indexes
            .index
            .into_iter()
            .flat_map(|index| index.artist)
            .collect();
        if artists.iter().any(|artist| artist.id.trim().is_empty()) {
            return Err("The server returned a library item without an identity.".into());
        }
        Ok(artists)
    }

    pub async fn browse(&self, query: &Query, offset: usize) -> Result<Items, String> {
        let mut params = vec![("offset", offset.to_string())];
        let (endpoint, container, field) = match query {
            Query::Albums(order) => {
                return self.album_list(offset, *order).await.map(Items::Albums);
            }
            Query::Artists => return self.artists().await.map(Items::Artists),
            Query::Songs => {
                params = vec![
                    ("query", String::new()),
                    ("artistCount", "0".into()),
                    ("albumCount", "0".into()),
                    ("songCount", PAGE_SIZE.to_string()),
                    ("songOffset", offset.to_string()),
                ];
                ("search3", "searchResult3", "song")
            }
            Query::Genres => {
                params.clear();
                ("getGenres", "genres", "genre")
            }
            Query::GenreSongs(genre) => {
                params.extend([("genre", genre.clone()), ("count", PAGE_SIZE.to_string())]);
                ("getSongsByGenre", "songsByGenre", "song")
            }
            Query::GenreAlbums(genre) => {
                params.extend([
                    ("genre", genre.clone()),
                    ("type", "byGenre".into()),
                    ("size", PAGE_SIZE.to_string()),
                ]);
                ("getAlbumList2", "albumList2", "album")
            }
        };
        let items = match query {
            Query::Songs => {
                #[derive(Deserialize)]
                struct Songs {
                    #[serde(default)]
                    song: Option<Vec<Song>>,
                }
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct Body {
                    status: Option<String>,
                    error: Option<super::api::SubsonicError>,
                    open_subsonic: Option<bool>,
                    search_result3: Option<Songs>,
                }
                impl super::api::SubsonicBody for Body {
                    fn status(&self) -> Option<&str> {
                        self.status.as_deref()
                    }
                    fn error_code(&self) -> Option<u64> {
                        self.error.as_ref().and_then(|e| e.code)
                    }
                }
                let body: Body = self
                    .checked_request_typed(endpoint, &params)
                    .await
                    .map_err(|e| e.to_string())?;
                if body.open_subsonic != Some(true) {
                    return Err("This server does not advertise OpenSubsonic all-song browsing. You can still browse albums and genres.".into());
                }
                let songs = body
                    .search_result3
                    .ok_or("The server returned no library results object.")?
                    .song
                    .unwrap_or_default();
                Items::Songs(songs)
            }
            _ => {
                let mut body = self
                    .checked_request(endpoint, &params)
                    .await
                    .map_err(|e| e.to_string())?;
                let mut group = body
                    .as_object_mut()
                    .and_then(|map| map.remove(container))
                    .filter(|v| v.is_object())
                    .ok_or("The server returned no library results object.")?;
                let values = group
                    .as_object_mut()
                    .and_then(|map| map.remove(field))
                    .filter(|v| !v.is_null())
                    .unwrap_or_else(|| serde_json::json!([]));
                match query {
                    Query::GenreSongs(_) => Items::Songs(decode(values)?),
                    Query::GenreAlbums(_) | Query::Albums(_) => Items::Albums(decode(values)?),
                    Query::Genres => Items::Genres(decode(values)?),
                    Query::Songs | Query::Artists => unreachable!(),
                }
            }
        };
        if *query != Query::Genres && items.len() > PAGE_SIZE {
            return Err("The server returned more items than the requested page size.".into());
        }
        let invalid = match &items {
            Items::Songs(items) => items.iter().any(|item| item.id.is_empty()),
            Items::Albums(items) => items.iter().any(|item| item.id.is_empty()),
            Items::Genres(items) => items.iter().any(|item| item.value.trim().is_empty()),
            Items::Artists(items) => items.iter().any(|item| item.id.trim().is_empty()),
        };
        if invalid {
            return Err("The server returned a library item without an identity.".into());
        }
        Ok(items)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::navidrome::test_server::{Server, response};
    use crate::settings::ProxyConfig;

    #[tokio::test]
    async fn genre_requests_preserve_exact_names_and_independent_offsets() {
        let genre = "  R&B / موسيقى + 夜  ";
        let server = Server::spawn(move |request| {
            let path = request.split_whitespace().nth(1).unwrap();
            let url = reqwest::Url::parse(&format!("http://localhost{path}")).unwrap();
            let pairs: std::collections::HashMap<_, _> = url.query_pairs().collect();
            assert_eq!(pairs.get("genre").unwrap(), genre);
            assert_eq!(pairs.get("offset").unwrap(), "60");
            let body = if url.path().ends_with("getSongsByGenre.view") {
                assert_eq!(pairs.get("count").unwrap(), "60");
                br#"{"subsonic-response":{"status":"ok","songsByGenre":{"song":[{"id":"compilation-track","title":"Only this track has the genre"}]}}}"#.as_slice()
            } else {
                assert_eq!(pairs.get("type").unwrap(), "byGenre");
                br#"{"subsonic-response":{"status":"ok","albumList2":{}}}"#.as_slice()
            };
            response("200 OK", "", body)
        });
        let client =
            Client::new(&server.url, "listener", "dummy".into(), &ProxyConfig::Off).unwrap();
        assert_eq!(
            client
                .browse(&Query::GenreSongs(genre.into()), 60)
                .await
                .unwrap()
                .len(),
            1
        );
        assert!(
            client
                .browse(&Query::GenreAlbums(genre.into()), 60)
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn artists_flatten_the_server_index_in_its_order() {
        let server = Server::spawn(|request| {
            assert!(
                request.starts_with("GET /rest/getArtists.view?"),
                "{request}"
            );
            response(
                "200 OK",
                "",
                br##"{"subsonic-response":{"status":"ok","artists":{"ignoredArticles":"The","index":[
                    {"name":"A","artist":[{"id":"ar1","name":"Aphex Twin","coverArt":"ar-ar1","albumCount":4},{"id":"ar2","name":"The Avalanches"}]},
                    {"name":"#"},
                    {"name":"N","artist":[{"id":"ar3","name":"Nils Frahm","albumCount":1}]}
                ]}}}"##,
            )
        });
        let client =
            Client::new(&server.url, "listener", "dummy".into(), &ProxyConfig::Off).unwrap();
        let Items::Artists(artists) = client.browse(&Query::Artists, 0).await.unwrap() else {
            panic!("expected artists");
        };
        let names: Vec<_> = artists.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Aphex Twin", "The Avalanches", "Nils Frahm"]);
        assert_eq!(artists[0].cover_art.as_deref(), Some("ar-ar1"));
        assert_eq!(artists[0].album_count, 4);
        assert_eq!(artists[1].album_count, 0);

        let server = Server::spawn(|_| {
            response(
                "200 OK",
                "",
                br#"{"subsonic-response":{"status":"ok","artists":{"index":[{"name":"A","artist":[{"name":"No identity"}]}]}}}"#,
            )
        });
        let client =
            Client::new(&server.url, "listener", "dummy".into(), &ProxyConfig::Off).unwrap();
        assert!(client.browse(&Query::Artists, 0).await.is_err());
    }

    #[tokio::test]
    async fn all_songs_uses_empty_query_and_requires_the_server_declaration() {
        for supported in [true, false] {
            let server = Server::spawn(move |request| {
                let url = reqwest::Url::parse(&format!(
                    "http://localhost{}",
                    request.split_whitespace().nth(1).unwrap()
                ))
                .unwrap();
                let pairs: std::collections::HashMap<_, _> = url.query_pairs().collect();
                assert_eq!(pairs.get("query").unwrap(), "");
                assert_eq!(pairs.get("songOffset").unwrap(), "60");
                assert_eq!(pairs.get("artistCount").unwrap(), "0");
                assert_eq!(pairs.get("albumCount").unwrap(), "0");
                response("200 OK", "", serde_json::json!({"subsonic-response":{"status":"ok","openSubsonic":supported,"searchResult3":{}}}).to_string().as_bytes())
            });
            let client =
                Client::new(&server.url, "listener", "dummy".into(), &ProxyConfig::Off).unwrap();
            assert_eq!(client.browse(&Query::Songs, 60).await.is_ok(), supported);
        }
    }
}
