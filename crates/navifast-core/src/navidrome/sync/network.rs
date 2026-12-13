//! Read desired state before writing, including after a lost acknowledgement.
use super::{Item, Work};
use crate::navidrome::api::{Client, RequestError};

/// Check a single item's starred state via `getSong`/`getAlbum`/`getArtist`
/// instead of downloading the entire `getStarred2` catalogue.
async fn item_starred(client: &Client, item: &Item, desired: bool) -> Result<bool, RequestError> {
    let (_, id) = item.key();
    let (endpoint, field) = match item {
        Item::Song(_) => ("getSong", "song"),
        Item::Album(_) => ("getAlbum", "album"),
        Item::Artist(_) => ("getArtist", "artist"),
    };
    let body = match client.checked_request(endpoint, &[("id", id.into())]).await {
        Ok(body) => body,
        // Unstarring an item that was already deleted on the server is already satisfied.
        Err(RequestError::Missing) if !desired => return Ok(false),
        Err(error) => return Err(error),
    };
    let object = body
        .get(field)
        .and_then(|v| v.as_object())
        .ok_or_else(|| RequestError::Unconfirmed("The server returned no item metadata.".into()))?;
    Ok(object
        .get("starred")
        .and_then(|v| v.as_str())
        .is_some_and(|s| !s.is_empty()))
}

async fn matches(client: &Client, work: &Work) -> Result<bool, RequestError> {
    match work {
        Work::Favorite { item, starred } => {
            Ok(item_starred(client, item, *starred).await? == *starred)
        }
        Work::Rating {
            kind, id, value, ..
        } => Ok(client.checked_rating(*kind, id).await? == *value),
        Work::Listen { .. } => unreachable!("listens have no readback identity"),
    }
}

pub(super) async fn execute(client: &Client, work: &Work) -> Result<(), RequestError> {
    if let Work::Listen { report, .. } = work {
        return client.scrobble(report).await;
    }
    if matches(client, work).await? {
        return Ok(());
    }
    let written = match work {
        Work::Favorite { item, starred } => {
            let (kind, id) = item.key();
            client.set_favorite(kind, id, *starred).await
        }
        Work::Rating { id, value, .. } => client.set_rating(id, *value).await,
        Work::Listen { .. } => unreachable!(),
    };
    match written {
        Ok(()) => Ok(()),
        Err(RequestError::Unconfirmed(_)) => {
            if matches(client, work).await? {
                Ok(())
            } else {
                Err(RequestError::Unconfirmed(
                    "The server has not confirmed this change. Your intended value is kept.".into(),
                ))
            }
        }
        Err(error) => Err(error),
    }
}
