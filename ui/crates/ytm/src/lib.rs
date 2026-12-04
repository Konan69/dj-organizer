//! YouTube Music snapshots, staged downloads and cover art.

mod art;
mod download;
mod staging;
mod upstream;

use anyhow::{Result, ensure};
use dj_core::action::{Outcome, YtmAction};
use dj_core::paths::data_dir;
use dj_store::Store;
use reqwest::blocking::Client;
use serde_json::json;
use std::fs;
use std::io::ErrorKind;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn handle(store: &mut Store, action: YtmAction) -> Outcome {
    match action {
        YtmAction::Status => upstream::status(&store.conn),
        YtmAction::Pull => upstream::pull(&mut store.conn),
        YtmAction::Discover => upstream::discover(&mut store.conn),
        YtmAction::Stage => staging::stage(&mut store.conn),
        YtmAction::ListStaged => staging::list(store),
        YtmAction::SetStaged { video_id, status } => {
            staging::set_status(&store.conn, &video_id, &status)
        }
        YtmAction::DownloadApproved => Ok(serde_json::to_value(download::approved(store)?)?),
        YtmAction::SyncNow => sync_now(store),
        YtmAction::ArtGet { video_id } => Ok(json!({ "path": art::get(&video_id)? })),
    }
}

fn sync_now(store: &mut Store) -> Outcome {
    let client = http()?;
    if client.head(upstream::ORIGIN).send().is_err() {
        return Ok(json!({ "offline": true }));
    }

    let data = data_dir();
    let state = data.join("sync-state.json");
    #[derive(serde::Deserialize, serde::Serialize)]
    #[serde(rename_all = "camelCase")]
    struct SyncState {
        approve_staged_after: i64,
    }
    let state = match fs::read(&state) {
        Ok(bytes) => serde_json::from_slice::<SyncState>(&bytes)?,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            let value = SyncState {
                approve_staged_after: now(),
            };
            fs::create_dir_all(data)?;
            fs::write(state, serde_json::to_vec(&value)?)?;
            value
        }
        Err(error) => return Err(error.into()),
    };

    let pull = upstream::pull(&mut store.conn)?;
    let stage = staging::stage(&mut store.conn)?;
    let backfill = staging::backfill_memberships(&mut store.conn)?;
    let approved = store.conn.execute(
        "UPDATE ytm_staged SET status='approved'
         WHERE status='pending' AND COALESCE(flags,'')='' AND staged_at>?",
        [state.approve_staged_after],
    )?;
    let download = download::approved(store)?;
    Ok(json!({
        "pull": pull, "stage": stage, "membershipsAdded": backfill,
        "autoApproved": approved, "download": download,
    }))
}

fn http() -> Result<Client> {
    Ok(Client::builder().build()?)
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn validate_video_id(id: &str) -> Result<()> {
    ensure!(
        id.len() == 11
            && id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_'),
        "invalid YouTube video ID"
    );
    Ok(())
}
