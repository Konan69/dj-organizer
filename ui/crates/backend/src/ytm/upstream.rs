use crate::Backend;
use crate::paths::data_dir;
use crate::ytm::model::{
    DiscoveryReport, PlaylistError, PullReport, RefreshReport, RefreshedPlaylist, YtmStatus,
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use reqwest::blocking::Client;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

const ORIGIN: &str = "https://music.youtube.com";
const BROWSE: &str = "https://music.youtube.com/youtubei/v1/browse?prettyPrint=false";
const VERSION: &str = "1.20260928.01.00";
const AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    ytm_id: String,
    title: String,
    track_count: Option<i64>,
    tracks: Vec<Track>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Track {
    video_id: String,
    title: Option<String>,
    artist: String,
    sort: i64,
    #[serde(default)]
    unavailable: bool,
}

#[derive(Deserialize)]
struct WorkerSnapshot {
    playlists: Vec<Snapshot>,
    errors: Vec<PlaylistError>,
    pending: Vec<String>,
}

#[derive(Deserialize)]
struct Settings {
    ytm_seed_playlist: String,
}

fn seed(dir: &Path) -> Result<String> {
    let path = dir.join("settings.json");
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            include_bytes!("../../settings.json").to_vec()
        }
        Err(error) => return Err(error).with_context(|| format!("read {}", path.display())),
    };
    let settings: Settings =
        serde_json::from_slice(&bytes).with_context(|| format!("parse {}", path.display()))?;
    Ok(settings.ytm_seed_playlist)
}

impl Backend {
    pub fn ytm_status(&self) -> Result<YtmStatus> {
        let (owner, reason) =
            match seed(&self.data_dir).and_then(|id| Browse::new()?.first_playlist(&id)) {
                Ok(value) => (
                    author(playlist_header(&value)).map(|(owner, _)| owner.to_owned()),
                    None,
                ),
                Err(error) => (None, Some(error.to_string())),
            };
        let store = self.store.lock().unwrap();
        let conn = &store.conn;
        let (discovered, linked, fetched) = conn.query_row(
            "SELECT COUNT(*),COUNT(local_playlist_id),COUNT(CASE WHEN fetched_at>0 THEN 1 END) FROM ytm_playlists",
            [],
            |r| Ok((r.get::<_, u32>(0)?, r.get::<_, u32>(1)?, r.get::<_, u32>(2)?)),
        )?;
        let last_sync: Option<String> = conn
            .query_row(
                "SELECT value FROM meta WHERE key='last_ytm_sync'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        Ok(YtmStatus {
            reachable: reason.is_none(),
            reason,
            owner,
            last_sync: last_sync.and_then(|v| v.parse().ok()),
            discovered: discovered as usize,
            linked: linked as usize,
            fetched: fetched as usize,
        })
    }

    pub fn pull(&self) -> Result<PullReport> {
        let ids: Vec<String> = {
            let store = self.store.lock().unwrap();
            let mut stmt = store.conn.prepare(&format!(
                "SELECT y.ytm_id FROM ytm_playlists y JOIN playlists p ON p.id=y.local_playlist_id
                 WHERE p.name NOT IN ({}) ORDER BY y.ytm_id",
                super::staging::SYNC_EXCLUSIONS
            ))?;
            stmt.query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?
        };

        let result = worker_snapshot(&ids);
        let (mut playlists, failed, pending, worker_error) = match result {
            Ok(snapshot) => {
                let failed_set: HashSet<_> = snapshot
                    .errors
                    .iter()
                    .map(|e| e.playlist.as_str())
                    .collect();
                let playlists = snapshot
                    .playlists
                    .into_iter()
                    .filter(|p| ids.contains(&p.ytm_id) && !failed_set.contains(p.ytm_id.as_str()))
                    .collect::<Vec<_>>();
                let failed = ids
                    .iter()
                    .filter(|id| failed_set.contains(id.as_str()))
                    .cloned()
                    .collect();
                let pending = snapshot
                    .pending
                    .into_iter()
                    .filter(|id| ids.contains(id))
                    .collect();
                (playlists, failed, pending, None)
            }
            Err(error) => (Vec::new(), ids, Vec::new(), Some(error.to_string())),
        };
        let mut errors = Vec::new();
        if !failed.is_empty() {
            let mut browse = Browse::new()?;
            for id in failed {
                match browse.playlist(&id) {
                    Ok(playlist) => playlists.push(playlist),
                    Err(error) => errors.push(PlaylistError {
                        playlist: id,
                        error: error.to_string(),
                    }),
                }
            }
        }

        let refresh = ingest(&mut self.store.lock().unwrap().conn, playlists, errors)?;
        Ok(PullReport {
            refresh,
            pending,
            worker_error,
        })
    }

    pub fn ytm_refresh(
        &self,
        ids: Option<Vec<String>>,
        include_unlinked: bool,
    ) -> Result<RefreshReport> {
        let ids: Vec<String> = match ids {
            Some(ids) => {
                let mut seen = HashSet::new();
                ids.into_iter()
                    .filter(|id| seen.insert(id.clone()))
                    .collect()
            }
            None => {
                let store = self.store.lock().unwrap();
                let mut stmt = store.conn.prepare(if include_unlinked {
                    "SELECT ytm_id FROM ytm_playlists"
                } else {
                    "SELECT ytm_id FROM ytm_playlists WHERE local_playlist_id IS NOT NULL"
                })?;
                stmt.query_map([], |row| row.get(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?
            }
        };
        self.refresh_local_tracks()?;
        let (playlists, errors) = fetch_refresh(ids)?;
        ingest(&mut self.store.lock().unwrap().conn, playlists, errors)
    }
}

pub(crate) fn refresh_playlist(conn: &mut Connection, id: &str) -> Result<RefreshReport> {
    let (playlists, errors) = fetch_refresh(vec![id.to_owned()])?;
    ingest(conn, playlists, errors)
}

fn fetch_refresh(ids: Vec<String>) -> Result<(Vec<Snapshot>, Vec<PlaylistError>)> {
    let mut playlists = Vec::new();
    let mut errors = Vec::new();
    if !ids.is_empty() {
        let mut browse = Browse::new()?;
        for id in ids {
            match browse.playlist(&id) {
                Ok(playlist) => playlists.push(playlist),
                Err(error) => errors.push(PlaylistError {
                    playlist: id,
                    error: error.to_string().chars().take(200).collect(),
                }),
            }
        }
    }
    Ok((playlists, errors))
}

fn ingest(
    conn: &mut Connection,
    playlists: Vec<Snapshot>,
    errors: Vec<PlaylistError>,
) -> Result<RefreshReport> {
    let tx = conn.transaction()?;
    let now = super::now();
    for p in &playlists {
        tx.execute(
            "UPDATE ytm_playlists SET title=?,count=?,track_count=?,fetched_at=? WHERE ytm_id=?",
            params![p.title, p.tracks.len() as i64, p.track_count, now, p.ytm_id],
        )?;
        tx.execute("DELETE FROM ytm_tracks WHERE ytm_id=?", [&p.ytm_id])?;
        let mut insert = tx.prepare_cached(
            "INSERT OR REPLACE INTO ytm_tracks(ytm_id,video_id,title,artist,sort,unavailable)
             VALUES(?,?,?,?,?,?)",
        )?;
        for t in &p.tracks {
            insert.execute(params![
                p.ytm_id,
                t.video_id,
                t.title,
                t.artist,
                t.sort,
                t.unavailable
            ])?;
        }
    }
    tx.execute(
        "INSERT INTO meta(key,value) VALUES('last_ytm_sync',?)
         ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        [now.to_string()],
    )?;
    tx.commit()?;
    let refreshed: Vec<_> = playlists
        .into_iter()
        .map(|p| RefreshedPlaylist {
            playlist: p.title,
            count: p.tracks.len(),
        })
        .collect();
    Ok(RefreshReport { refreshed, errors })
}

fn worker_snapshot(ids: &[String]) -> Result<WorkerSnapshot> {
    let path = std::env::var_os("DJ_SYNC_ENV")
        .map(PathBuf::from)
        .unwrap_or_else(|| data_dir().join("sync.env"));
    let config = fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
    let mut url = None;
    let mut token = None;
    for line in config.lines() {
        let line = line
            .trim()
            .strip_prefix("export ")
            .unwrap_or_else(|| line.trim());
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        let value = value
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .or_else(|| value.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
            .unwrap_or(value);
        match key.trim() {
            "DJ_SYNC_URL" => url = Some(value.trim_end_matches('/')),
            "DJ_SYNC_TOKEN" => token = Some(value),
            _ => {}
        }
    }
    let (url, token) = url
        .zip(token)
        .filter(|(url, token)| !url.is_empty() && !token.is_empty())
        .context("DJ_SYNC_URL or DJ_SYNC_TOKEN missing in sync.env")?;
    let client = Client::builder().build()?;
    let put = client
        .put(format!("{url}/playlists"))
        .bearer_auth(token)
        .json(&json!({ "ids": ids }))
        .send()
        .map_err(|_| anyhow!("dj-sync playlists request failed"))?;
    ensure!(
        put.status().is_success(),
        "dj-sync playlists HTTP {}",
        put.status()
    );
    let response = client
        .get(format!("{url}/snapshot"))
        .bearer_auth(token)
        .send()
        .map_err(|_| anyhow!("dj-sync snapshot request failed"))?;
    ensure!(
        response.status().is_success(),
        "dj-sync snapshot HTTP {}",
        response.status()
    );
    response
        .json()
        .map_err(|_| anyhow!("invalid dj-sync snapshot"))
}

impl Backend {
    pub fn discover(&self) -> Result<DiscoveryReport> {
        let id = seed(&self.data_dir)?;
        let mut browse = Browse::new()?;
        let seed = browse.first_playlist(&id)?;
        let (owner, channel) =
            author(playlist_header(&seed)).context("no channel on seed playlist")?;
        let page = browse.request(json!({ "browseId": channel }))?;
        let name = text(&page["header"]["musicVisualHeaderRenderer"]["title"]);
        let owner = if name.is_empty() { owner } else { &name };
        let sections = &page["contents"]["singleColumnBrowseResultsRenderer"]["tabs"][0]["tabRenderer"]
            ["content"]["sectionListRenderer"]["contents"];
        let sections = sections
            .as_array()
            .context("channel sections unavailable")?;
        let carousel = sections
            .iter()
            .map(|s| &s["musicCarouselShelfRenderer"])
            .find(|c| {
                text(&c["header"]["musicCarouselShelfBasicHeaderRenderer"]["title"])
                    .to_ascii_lowercase()
                    .contains("playlist")
            });
        let mut sources = Vec::new();
        if let Some(carousel) = carousel {
            let more = &carousel["header"]["musicCarouselShelfBasicHeaderRenderer"]["moreContentButton"]
                ["buttonRenderer"]["navigationEndpoint"]["browseEndpoint"];
            if let Some(params) = more["params"].as_str() {
                let id = more["browseId"].as_str().unwrap_or(channel);
                let page = browse.request(json!({ "browseId": id, "params": params }))?;
                let sections = &page["contents"]["singleColumnBrowseResultsRenderer"]["tabs"][0]["tabRenderer"]
                    ["content"]["sectionListRenderer"]["contents"];
                if let Some(items) = sections[0]["gridRenderer"]["items"].as_array() {
                    sources = items.iter().filter_map(source).collect();
                }
            }
            if sources.is_empty()
                && let Some(items) = carousel["contents"].as_array()
            {
                sources = items.iter().filter_map(source).collect();
            }
        }
        link_discovered(
            &mut self.store.lock().unwrap().conn,
            sources,
            owner,
            channel,
        )
    }
}

fn source(item: &Value) -> Option<(String, String)> {
    let card = item.get("musicTwoRowItemRenderer")?;
    let id = card["navigationEndpoint"]["browseEndpoint"]["browseId"]
        .as_str()?
        .strip_prefix("VL")?;
    Some((id.to_owned(), text(&card["title"])))
}

fn link_discovered(
    conn: &mut Connection,
    sources: Vec<(String, String)>,
    owner: &str,
    channel: &str,
) -> Result<DiscoveryReport> {
    let locals: Vec<(i64, String, bool)> = {
        let mut stmt = conn.prepare(
            "SELECT id,name,EXISTS(SELECT 1 FROM ytm_playlists WHERE local_playlist_id=p.id)
             FROM playlists p ORDER BY id",
        )?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?
    };
    let local_keys: Vec<_> = locals
        .iter()
        .map(|(id, name, _)| (*id, key(name)))
        .collect();
    let mut claims = HashMap::<i64, (usize, usize)>::new();
    let wants: Vec<_> = sources
        .iter()
        .map(|(_, title)| {
            let title = key(title);
            let exact: Vec<_> = local_keys.iter().filter(|(_, key)| *key == title).collect();
            let wanted = match exact.as_slice() {
                [(id, _)] => Some((*id, true)),
                [] => {
                    let loose: Vec<_> = local_keys
                        .iter()
                        .filter(|(_, key)| key.contains(&title) || title.contains(key))
                        .collect();
                    match loose.as_slice() {
                        [(id, _)] => Some((*id, false)),
                        _ => None,
                    }
                }
                _ => None,
            };
            if let Some((id, exact)) = wanted {
                let count = claims.entry(id).or_default();
                if exact {
                    count.0 += 1;
                } else {
                    count.1 += 1;
                }
            }
            wanted
        })
        .collect();
    let tx = conn.transaction()?;
    let mut linked = 0;
    let mut ambiguous = 0;
    for ((ytm_id, title), wanted) in sources.iter().zip(wants) {
        let link = wanted.and_then(|(id, exact)| {
            if exact || claims[&id] == (0, 1) {
                linked += 1;
                Some(id)
            } else {
                ambiguous += 1;
                None
            }
        });
        tx.execute(
            "INSERT INTO ytm_playlists(ytm_id,title,count,local_playlist_id,fetched_at)
             VALUES(?,?,0,?,0) ON CONFLICT(ytm_id) DO UPDATE SET title=excluded.title,
             local_playlist_id=COALESCE(ytm_playlists.local_playlist_id,excluded.local_playlist_id)",
            params![ytm_id,title,link],
        )?;
    }
    tx.commit()?;
    let unlinked: Vec<_> = locals
        .into_iter()
        .filter_map(|(id, name, linked)| (!linked && !claims.contains_key(&id)).then_some(name))
        .collect();
    Ok(DiscoveryReport {
        owner: owner.to_owned(),
        channel: channel.to_owned(),
        found: sources.len(),
        linked,
        ambiguous,
        unlinked_local: unlinked,
    })
}

fn key(name: &str) -> String {
    name.to_ascii_lowercase()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect()
}

struct Browse {
    client: Client,
    visitor: Option<String>,
}

impl Browse {
    fn new() -> Result<Self> {
        let client = Client::builder().build()?;
        let visitor = client
            .get(ORIGIN)
            .header("user-agent", AGENT)
            .header("cookie", "SOCS=CAI")
            .send()
            .and_then(|response| response.error_for_status())
            .and_then(|response| response.text())
            .ok()
            .and_then(|body| {
                let (_, rest) = body.split_once("\"VISITOR_DATA\":\"")?;
                let (id, _) = rest.split_once('"')?;
                Some(id.to_owned())
            });
        Ok(Self { client, visitor })
    }

    fn request(&mut self, mut body: Value) -> Result<Value> {
        let mut context = json!({
            "clientName": "WEB_REMIX", "clientVersion": VERSION,
            "hl": "en", "gl": "US", "userAgent": AGENT,
        });
        if let Some(visitor) = &self.visitor {
            context["visitorData"] = json!(visitor);
        }
        body["context"] = json!({ "client": context, "user": {} });
        let mut request = self
            .client
            .post(BROWSE)
            .header("user-agent", AGENT)
            .header("origin", ORIGIN)
            .header("x-origin", ORIGIN)
            .header("referer", format!("{ORIGIN}/"))
            .header("accept-language", "en-US,en;q=0.9")
            .header("x-youtube-client-name", "67")
            .header("x-youtube-client-version", VERSION)
            .header("cookie", "SOCS=CAI")
            .json(&body);
        if let Some(visitor) = &self.visitor {
            request = request.header("x-goog-visitor-id", visitor);
        }
        let response = request
            .send()
            .context("YouTube Music browse request failed")?;
        ensure!(
            response.status().is_success(),
            "YouTube Music browse HTTP {}",
            response.status()
        );
        let value: Value = response.json()?;
        if let Some(visitor) = value["responseContext"]["visitorData"].as_str() {
            self.visitor = Some(visitor.to_owned());
        }
        Ok(value)
    }

    fn first_playlist(&mut self, id: &str) -> Result<Value> {
        let browse_id = if id.starts_with("VL") {
            id.to_owned()
        } else {
            format!("VL{id}")
        };
        let value = self.request(json!({ "browseId": browse_id }))?;
        ensure!(
            !playlist_header(&value).is_null(),
            "playlist unreadable: {id}"
        );
        Ok(value)
    }

    fn playlist(&mut self, id: &str) -> Result<Snapshot> {
        let first = self.first_playlist(id)?;
        let header = playlist_header(&first);
        let title = text(&header["title"]);
        let title = if title.is_empty() {
            id.to_owned()
        } else {
            title
        };
        let count = text(&header["secondSubtitle"]);
        let words: Vec<_> = count.split_whitespace().collect();
        let track_count = words.windows(2).find_map(|pair| {
            let unit = pair[1].to_ascii_lowercase();
            matches!(
                unit.as_str(),
                "song" | "songs" | "track" | "tracks" | "video" | "videos"
            )
            .then(|| pair[0].replace(',', "").parse().ok())
            .flatten()
        });
        let mut page = first["contents"]["twoColumnBrowseResultsRenderer"]["secondaryContents"]
            ["sectionListRenderer"]["contents"][0]["musicPlaylistShelfRenderer"]["contents"].clone();
        let mut tracks = Vec::new();
        for _ in 0..100 {
            let items = page.as_array().context("playlist shelf missing")?;
            for item in items {
                if let Some(track) = track(item, tracks.len() as i64) {
                    tracks.push(track);
                }
            }
            let token = items.last().and_then(|item| {
                item["continuationItemRenderer"]
                ["continuationEndpoint"]["continuationCommand"]["token"].as_str()
            });
            let Some(token) = token else {
                return Ok(Snapshot {
                    ytm_id: id.to_owned(),
                    title,
                    track_count,
                    tracks,
                });
            };
            let next = self.request(json!({ "continuation": token }))?;
            page = next["onResponseReceivedActions"][0]["appendContinuationItemsAction"]
                ["continuationItems"].clone();
        }
        bail!("playlist pagination limit exceeded: {id}");
    }
}

fn playlist_header(value: &Value) -> &Value {
    &value["contents"]["twoColumnBrowseResultsRenderer"]["tabs"][0]["tabRenderer"]["content"]["sectionListRenderer"]
        ["contents"][0]["musicResponsiveHeaderRenderer"]
}

fn author(header: &Value) -> Option<(&str, &str)> {
    let facepile = &header["facepile"]["avatarStackViewModel"];
    let endpoint = &facepile["rendererContext"]["commandContext"]["onTap"]["innertubeCommand"]["browseEndpoint"];
    if let Some(id) = endpoint["browseId"].as_str() {
        return Some((facepile["text"]["content"].as_str()?, id));
    }
    let author = &header["straplineTextOne"]["runs"][0];
    Some((
        author["text"].as_str()?,
        author["navigationEndpoint"]["browseEndpoint"]["browseId"].as_str()?,
    ))
}

fn text(value: &Value) -> String {
    value["runs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|run| run["text"].as_str())
        .collect()
}

fn track(item: &Value, sort: i64) -> Option<Track> {
    let item = &item["musicResponsiveListItemRenderer"];
    let video_id = item["playlistItemData"]["videoId"].as_str()?.to_owned();
    let column =
        |i: usize| &item["flexColumns"][i]["musicResponsiveListItemFlexColumnRenderer"]["text"];
    let title = text(column(0));
    let artist = column(1)["runs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| r["text"].as_str().map(str::trim))
        .filter(|name| !matches!(*name, "" | "," | "&" | "•"))
        .collect::<Vec<_>>()
        .join(", ");
    let unavailable =
        item["musicItemRendererDisplayPolicy"] == "MUSIC_ITEM_RENDERER_DISPLAY_POLICY_GREY_OUT";
    Some(Track {
        video_id,
        title: (!title.is_empty()).then_some(title),
        artist,
        sort,
        unavailable,
    })
}
