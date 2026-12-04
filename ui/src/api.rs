use std::time::Duration;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

pub const ROOT: &str = "http://localhost:8765/api";
pub type Id = i64;
pub type Result<T> = std::result::Result<T, String>;

#[derive(Deserialize)]
pub struct LibraryState {
    pub tracks: Vec<Track>,
    pub playlists: Vec<Playlist>,
    pub counts: Counts,
    pub changes: Changes,
    pub plan: Plan,
    #[serde(rename = "duplicateIds")]
    pub duplicate_ids: Vec<Id>,
}

#[derive(Deserialize)]
pub struct Track {
    pub id: Id,
    pub filename: String,
    pub folder: String,
    #[serde(default)]
    pub ext: String,
    pub size: Option<i64>,
    pub added_at: Option<i64>,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub duration: Option<f64>,
    pub bitrate: Option<i64>,
    pub favorite: u8,
    pub playlists: Vec<Id>,
    #[serde(rename = "pendingDelete")]
    pub pending_delete: bool,
}

impl Track {
    pub fn name(&self) -> &str {
        self.title.as_deref().unwrap_or(&self.filename)
    }
}

#[derive(Deserialize)]
pub struct Playlist {
    pub id: Id,
    pub name: String,
    pub count: usize,
    pub is_manual: u8,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Counts {
    pub tracks: usize,
    pub favorites: usize,
    pub unfiled: usize,
    pub pending_deletes: usize,
    pub duplicates: usize,
    pub learn_open: usize,
}

#[derive(Deserialize)]
pub struct Changes {
    pub clean: bool,
}

#[derive(Deserialize)]
pub struct Plan {
    pub rekordbox: RekordboxPlan,
}

#[derive(Deserialize)]
pub struct RekordboxPlan {
    pub pending: usize,
    pub stale: bool,
}

#[derive(Deserialize)]
pub struct Facts {
    pub tracks: Vec<TrackFacts>,
}

#[derive(Deserialize)]
pub struct TrackFacts {
    #[serde(rename = "trackId")]
    pub id: Id,
    pub bpm: Option<f64>,
    pub key: Option<String>,
}

pub struct Api(ureq::Agent);

impl Api {
    pub fn new() -> Self {
        Self(
            ureq::Agent::config_builder()
                .timeout_connect(Some(Duration::from_secs(3)))
                .proxy(None)
                .http_status_as_error(false)
                .build()
                .into(),
        )
    }

    pub fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        read(self.0.get(&format!("{ROOT}{path}")).call())
    }

    pub fn post<T: DeserializeOwned>(&self, path: &str, body: Value) -> Result<T> {
        read(self.0.post(&format!("{ROOT}{path}")).send_json(body))
    }

    pub fn put<T: DeserializeOwned>(&self, path: &str, body: Value) -> Result<T> {
        read(self.0.put(&format!("{ROOT}{path}")).send_json(body))
    }

    pub fn patch<T: DeserializeOwned>(&self, path: &str, body: Value) -> Result<T> {
        read(self.0.patch(&format!("{ROOT}{path}")).send_json(body))
    }

    pub fn delete<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        read(self.0.delete(&format!("{ROOT}{path}")).call())
    }

    /// A non-JSON GET (run sheet, M3U8, plan text).
    pub fn get_text(&self, path: &str) -> Result<String> {
        let mut response = self.0.get(&format!("{ROOT}{path}")).call().map_err(|err| err.to_string())?;
        let status = response.status();
        let text = response.body_mut().read_to_string().map_err(|err| err.to_string())?;
        if !status.is_success() {
            return Err(format!("Server returned HTTP {status}"));
        }
        Ok(text)
    }

    /// A binary GET (thumbnails, cover art).
    pub fn get_bytes(&self, path: &str) -> Result<Vec<u8>> {
        let mut response = self.0.get(&format!("{ROOT}{path}")).call().map_err(|err| err.to_string())?;
        let status = response.status();
        let bytes = response
            .body_mut()
            .with_config()
            .limit(32 * 1024 * 1024)
            .read_to_vec()
            .map_err(|err| err.to_string())?;
        if !status.is_success() {
            return Err(format!("Server returned HTTP {status}"));
        }
        Ok(bytes)
    }

    pub fn membership(&self, playlist: Id, ids: &[Id], add: bool) -> Result<usize> {
        if ids.is_empty() {
            return Ok(0);
        }
        #[derive(Deserialize)]
        struct Membership {
            changed: usize,
        }
        let result: Membership = self.post(
            "/membership",
            json!({
                "trackIds": ids,
                "playlistId": playlist,
                "op": if add { "add" } else { "remove" },
            }),
        )?;
        Ok(result.changed)
    }
}

fn read<T: DeserializeOwned>(
    response: std::result::Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<T> {
    let mut response = response.map_err(|err| err.to_string())?;
    let status = response.status();
    let body: Value = response
        .body_mut()
        .with_config()
        .limit(64 * 1024 * 1024)
        .read_json()
        .map_err(|err| format!("HTTP {status}: {err}"))?;
    if let Some(error) = body.get("error").and_then(Value::as_str) {
        return Err(error.to_owned());
    }
    if !status.is_success() {
        return Err(format!("Server returned HTTP {status}"));
    }
    serde_json::from_value(body).map_err(|err| err.to_string())
}
