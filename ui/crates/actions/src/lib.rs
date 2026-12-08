use std::sync::Arc;

use anyhow::{Context, Result};
use backend::Id as TrackId;
use backend::analysis::AnalysisPhrase;
use backend::prep::{Draft, GapKind, OpenedSet, SetSummary, SuggestionRequest};
use backend::{Backend, Track};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const SURFACE_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    #[schemars(description = "Summarize the library and list its playlists.")]
    LibrarySummary,
    #[schemars(description = "Find tracks by title, artist, filename, playlist, key, or BPM.")]
    SearchTracks {
        query: Option<String>,
        playlist_id: Option<TrackId>,
        key: Option<String>,
        bpm_min: Option<f64>,
        bpm_max: Option<f64>,
        limit: Option<usize>,
    },
    #[schemars(description = "Read a track's metadata and analysis summary.")]
    TrackDetails { track: TrackId },
    #[schemars(description = "Queue selected tracks or all tracks missing analysis.")]
    AnalyzeTracks { tracks: Option<Vec<TrackId>> },
    #[schemars(description = "Stage tracks to be added to or removed from a playlist.")]
    PlaylistMembership {
        playlist: TrackId,
        tracks: Vec<TrackId>,
        add: bool,
    },
    #[schemars(
        description = "Stage a move into a playlist, optionally removing tracks from a source playlist."
    )]
    MoveTracks {
        from: Option<TrackId>,
        to: TrackId,
        tracks: Vec<TrackId>,
    },
    #[schemars(description = "Replace the user-edited sections of a track.")]
    EditSections {
        track: TrackId,
        sections: Vec<SectionInput>,
    },
    #[schemars(description = "List saved sets.")]
    ListSets,
    #[schemars(description = "Read a saved set or the active set when no ID is supplied.")]
    GetSet { set_id: Option<String> },
    #[schemars(description = "Create and activate a set, optionally starting from the active set.")]
    CreateSet {
        name: String,
        from_current: Option<bool>,
    },
    #[schemars(description = "Open a saved set and show it when the GUI is available.")]
    OpenSet { id: String },
    #[schemars(description = "Rename a saved set.")]
    RenameSet { id: String, name: String },
    #[schemars(description = "Delete a saved set from Headroom.")]
    DeleteSet { id: String },
    #[schemars(description = "Replace the ordered track list of a saved or active set.")]
    SetTracks {
        set_id: Option<String>,
        track_ids: Vec<TrackId>,
    },
    #[schemars(
        description = "Update the supplied settings for a transition in a saved or active set."
    )]
    UpdateTransition {
        set_id: Option<String>,
        from_track: TrackId,
        to_track: TrackId,
        bars: Option<u8>,
        #[schemars(
            description = "bass-swap, crossfade, high-to-low, low-to-high, echo-out, cut, or custom"
        )]
        preset: Option<String>,
        notes: Option<String>,
        #[schemars(description = "not-tried, needs-work, or works")]
        rehearsal: Option<String>,
        offset_beats: Option<f64>,
    },
    #[schemars(
        description = "Suggest tracks to follow the seed or the track at the supplied zero-based index."
    )]
    SuggestNext {
        set_id: Option<String>,
        after_index: Option<usize>,
        limit: Option<usize>,
    },
    #[schemars(description = "Find missing files and analysis in a saved or active set.")]
    SetGaps { set_id: Option<String> },
    #[schemars(description = "Start preview playback in the GUI.")]
    PreviewPlay { track: TrackId },
    #[schemars(description = "Pause preview playback in the GUI.")]
    PreviewPause,
    #[schemars(description = "Show a tab in the GUI.")]
    ShowTab { tab: Tab },
    #[schemars(description = "Select a track in the GUI.")]
    SelectTrack { track: TrackId },
    #[schemars(description = "Read live two-deck playback and controller state.")]
    LiveStatus,
    #[schemars(description = "Load a library track onto deck 1 or deck 2.")]
    DeckLoad {
        deck: u8,
        track: TrackId,
        cue_sec: Option<f64>,
    },
    #[schemars(description = "Control deck play, pause, cue, seek, or bar jump such as -8 bars.")]
    DeckTransport {
        deck: u8,
        playing: Option<bool>,
        cue: Option<bool>,
        seek_sec: Option<f64>,
        jump_bars: Option<i32>,
    },
    #[schemars(description = "Adjust deck EQ, filter, fader, echo, loop, or beat sync.")]
    DeckControls {
        deck: u8,
        eq_low: Option<f32>,
        eq_mid: Option<f32>,
        eq_high: Option<f32>,
        cfx: Option<f32>,
        fader: Option<f32>,
        echo: Option<bool>,
        loop_bars: Option<u8>,
        loop_active: Option<bool>,
        sync: Option<bool>,
    },
    #[schemars(description = "Set the crossfader position from 0.0 (deck 1) to 1.0 (deck 2).")]
    Crossfader { value: f32 },
    #[schemars(description = "Toggle headphone cue monitoring for deck 1 or deck 2 and optional cue/master mix.")]
    HeadphoneCue {
        deck: u8,
        enabled: bool,
        mix: Option<f32>,
    },
    #[schemars(description = "Load a transition drill onto decks 1 and 2 and switch to Practise.")]
    StartDrill {
        from_track: TrackId,
        to_track: TrackId,
        bars: Option<u8>,
        preset: Option<String>,
        mode: Option<String>,
    },
    #[schemars(description = "Record a practice take with its telemetry events and run diagnostics.")]
    RecordAttempt {
        set_id: Option<String>,
        from_track: Option<TrackId>,
        to_track: Option<TrackId>,
        mode: Option<String>,
        bpm: Option<f64>,
        planned_bars: Option<u8>,
        events: Vec<AttemptEventInput>,
        notes: Option<String>,
    },
    #[schemars(description = "List recent practice attempts and diagnostics.")]
    ListAttempts { limit: Option<usize> },
    #[schemars(description = "Read a practice attempt and its recorded telemetry events.")]
    GetAttempt { attempt_id: i64 },
    #[schemars(description = "Update the rating or coaching notes on a practice attempt.")]
    ReviewAttempt {
        attempt_id: i64,
        rating: Option<String>,
        notes: Option<String>,
    },
    #[schemars(description = "List saved mixes and tutorial videos in Learn.")]
    ListLearnVideos,
    #[schemars(description = "Save a YouTube mix or tutorial video into Learn.")]
    SaveLearnVideo {
        url: String,
        kind: Option<String>,
        topic: Option<String>,
        title: Option<String>,
        notes: Option<String>,
        chapters: Option<Vec<LearnChapterInput>>,
    },
    #[schemars(description = "Update status, notes, topic, or saved playback position on a Learn video.")]
    UpdateLearnVideo {
        video_id: String,
        status: Option<String>,
        notes: Option<String>,
        position: Option<u64>,
        topic: Option<String>,
    },
    #[schemars(description = "Remove a saved video from Learn.")]
    RemoveLearnVideo { video_id: String },
    #[schemars(description = "Decompose a saved mix into timestamped segments cross-referenced with the library.")]
    DecomposeMix {
        video_id: String,
        audio_path: Option<String>,
    },
    #[schemars(description = "Read the saved tracklist decomposition for a Learn mix.")]
    GetMixDecomposition { video_id: String },
    #[schemars(description = "Match a local audio file or snippet against library track fingerprints.")]
    MatchAudioLibrary {
        path: String,
        start_sec: Option<f64>,
        duration_sec: Option<f64>,
        limit: Option<usize>,
    },
    #[schemars(description = "Create or update a set from the library tracks matched in a decomposed mix.")]
    SendMixToSet {
        video_id: String,
        set_name: Option<String>,
        set_id: Option<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AttemptEventInput {
    pub time_sec: f64,
    pub bar: Option<f64>,
    pub deck: u8,
    pub kind: String,
    pub value: f64,
    pub extra: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct LearnChapterInput {
    pub start: u64,
    pub title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SectionInput {
    pub start: f64,
    pub end: f64,
    pub label: String,
    pub kind: u16,
    pub mood: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Tab {
    Library,
    Set,
    Studio,
    Practise,
    Perform,
    Learn,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "command", rename_all = "snake_case")]
pub enum UiCommand {
    PreviewPlay { track: TrackId },
    PreviewPause,
    ShowTab { tab: Tab },
    SelectTrack { track: TrackId },
    OpenSet { id: String },
    DeckLoad {
        deck: u8,
        track: TrackId,
        cue_sec: Option<f64>,
    },
    DeckTransport {
        deck: u8,
        playing: Option<bool>,
        cue: Option<bool>,
        seek_sec: Option<f64>,
        jump_bars: Option<i32>,
    },
    DeckControls {
        deck: u8,
        eq_low: Option<f32>,
        eq_mid: Option<f32>,
        eq_high: Option<f32>,
        cfx: Option<f32>,
        fader: Option<f32>,
        echo: Option<bool>,
        loop_bars: Option<u8>,
        loop_active: Option<bool>,
        sync: Option<bool>,
    },
    Crossfader { value: f32 },
    HeadphoneCue {
        deck: u8,
        enabled: bool,
        mix: Option<f32>,
    },
    StartDrill {
        from_track: TrackId,
        to_track: TrackId,
        bars: u8,
        preset: Option<String>,
        mode: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "scope", rename_all = "snake_case")]
pub enum Invalidation {
    Library,
    Sets,
    Analysis { tracks: Vec<TrackId> },
    Attempts,
    Learn,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ActionOutcome {
    pub data: serde_json::Value,
    pub invalidation: Vec<Invalidation>,
    pub ui_dispatched: bool,
}

pub trait UiControl: Send + Sync {
    fn send(&self, command: UiCommand) -> bool;
}

pub trait Invalidator: Send + Sync {
    fn invalidate(&self, scopes: &[Invalidation]);
}

pub trait AnalysisEnqueuer: Send + Sync {
    fn enqueue(&self, tracks: &[TrackId]) -> usize;
}

pub trait LiveStateReader: Send + Sync {
    fn read(&self) -> Option<Value>;
}

#[derive(Default)]
pub struct NoopLiveState;

impl LiveStateReader for NoopLiveState {
    fn read(&self) -> Option<Value> {
        None
    }
}

#[derive(Default)]
pub struct NoopUi;

impl UiControl for NoopUi {
    fn send(&self, _: UiCommand) -> bool {
        false
    }
}

#[derive(Default)]
pub struct NoopInvalidator;

impl Invalidator for NoopInvalidator {
    fn invalidate(&self, _: &[Invalidation]) {}
}

#[derive(Default)]
pub struct NoopAnalysis;

impl AnalysisEnqueuer for NoopAnalysis {
    fn enqueue(&self, _: &[TrackId]) -> usize {
        0
    }
}

pub struct Dispatcher {
    backend: Arc<Backend>,
    ui: Arc<dyn UiControl>,
    invalidator: Arc<dyn Invalidator>,
    analysis: Arc<dyn AnalysisEnqueuer>,
    live_state: Arc<dyn LiveStateReader>,
}

impl Dispatcher {
    pub fn new(
        backend: Arc<Backend>,
        ui: Arc<dyn UiControl>,
        invalidator: Arc<dyn Invalidator>,
        analysis: Arc<dyn AnalysisEnqueuer>,
    ) -> Self {
        Self {
            backend,
            ui,
            invalidator,
            analysis,
            live_state: Arc::new(NoopLiveState),
        }
    }

    pub fn with_live_state(mut self, live_state: Arc<dyn LiveStateReader>) -> Self {
        self.live_state = live_state;
        self
    }

    pub fn live_state(&self) -> Option<Value> {
        self.live_state.read()
    }

    pub fn backend(&self) -> &Arc<Backend> {
        &self.backend
    }

    pub fn send_ui(&self, command: UiCommand) -> bool {
        self.ui.send(command)
    }

    pub fn invalidate(&self, scopes: &[Invalidation]) {
        if !scopes.is_empty() {
            self.invalidator.invalidate(scopes);
        }
    }

    pub fn dispatch(&self, action: Action) -> Result<ActionOutcome> {
        let backend = &self.backend;
        let mut invalidation = Vec::new();
        let mut ui_dispatched = false;
        let data = match action {
            Action::LibrarySummary => {
                let state = backend.state()?;
                let counts = state.counts;
                let playlists: Vec<_> = state
                    .playlists
                    .iter()
                    .map(|playlist| {
                        json!({
                            "id": playlist.id,
                            "name": playlist.name,
                            "kind": playlist.kind.as_str(),
                            "parent_id": playlist.parent_id,
                            "count": playlist.count,
                            "is_manual": playlist.is_manual,
                        })
                    })
                    .collect();
                json!({
                    "track_count": counts.tracks,
                    "counts": {
                        "tracks": counts.tracks,
                        "favorites": counts.favorites,
                        "unfiled": counts.unfiled,
                        "pending_deletes": counts.pending_deletes,
                        "duplicates": counts.duplicates,
                        "learn_open": counts.learn_open,
                    },
                    "playlists": playlists,
                })
            }
            Action::SearchTracks {
                query,
                playlist_id,
                key,
                bpm_min,
                bpm_max,
                limit,
            } => {
                let query = query
                    .as_deref()
                    .map(str::trim)
                    .filter(|q| !q.is_empty())
                    .map(str::to_lowercase);
                let mut found = Vec::new();
                for track in backend.state()?.tracks {
                    if found.len() == limit.unwrap_or(50) {
                        break;
                    }
                    if playlist_id.is_some_and(|id| !track.playlists.contains(&id)) {
                        continue;
                    }
                    if let Some(query) = &query
                        && ![
                            track.name(),
                            track.artist.as_deref().unwrap_or_default(),
                            &track.filename,
                        ]
                        .iter()
                        .any(|value| value.to_lowercase().contains(query))
                    {
                        continue;
                    }
                    let info = backend.track_info(track.id)?;
                    if key.as_ref().is_some_and(|key| {
                        !info
                            .key
                            .as_ref()
                            .is_some_and(|value| value.eq_ignore_ascii_case(key.trim()))
                    }) || bpm_min.is_some_and(|min| !info.bpm.is_some_and(|bpm| bpm >= min))
                        || bpm_max.is_some_and(|max| !info.bpm.is_some_and(|bpm| bpm <= max))
                    {
                        continue;
                    }
                    let mut result = track_json(&track);
                    result["bpm"] = json!(info.bpm);
                    result["key"] = json!(info.key);
                    found.push(result);
                }
                json!(found)
            }
            Action::TrackDetails { track } => {
                let metadata = backend
                    .state()?
                    .tracks
                    .into_iter()
                    .find(|item| item.id == track)
                    .context("Track not found")?;
                let track_info = backend.track_info(track)?;
                let analysis = backend.analysis(track)?;
                json!({
                    "track": track_json(&metadata),
                    "track_info": track_info,
                    "analysis": {
                        "status": analysis.status,
                        "duration": analysis.duration,
                        "bpm": track_info.bpm,
                        "key": track_info.key,
                        "loudness": analysis.loudness,
                        "phrases": analysis.phrases,
                        "cues": analysis.cues,
                        "beat_count": analysis.beats.len(),
                    },
                })
            }
            Action::AnalyzeTracks { tracks } => {
                let tracks = match tracks {
                    Some(tracks) => tracks,
                    None => backend.tracks_missing_analysis()?,
                };
                let enqueued = self.analysis.enqueue(&tracks);
                if enqueued > 0 {
                    invalidation.push(Invalidation::Analysis { tracks });
                }
                json!({ "enqueued": enqueued })
            }
            Action::PlaylistMembership {
                playlist,
                tracks,
                add,
            } => {
                let changed = backend.membership(playlist, &tracks, add)?;
                invalidation.push(Invalidation::Library);
                json!({ "changed": changed })
            }
            Action::MoveTracks { from, to, tracks } => {
                let moved = backend.move_tracks(from, to, &tracks)?;
                invalidation.push(Invalidation::Library);
                json!({ "added": moved.added, "removed": moved.removed })
            }
            Action::EditSections { track, sections } => {
                let sections = sections
                    .into_iter()
                    .map(|section| AnalysisPhrase {
                        start: section.start,
                        end: section.end,
                        label: section.label,
                        kind: section.kind,
                        mood: section.mood,
                    })
                    .collect();
                backend.edit_sections(track, sections)?;
                invalidation.push(Invalidation::Analysis {
                    tracks: vec![track],
                });
                Value::Null
            }
            Action::ListSets => json!(backend.sets()?.iter().map(summary_json).collect::<Vec<_>>()),
            Action::GetSet { set_id } => draft_json(&backend.draft(set_id.as_deref())?)?,
            Action::CreateSet { name, from_current } => {
                let active = backend.draft(None)?;
                let opened = backend.create_set(
                    &name,
                    from_current.unwrap_or(false),
                    (&active.set_id, active.revision),
                )?;
                invalidation.push(Invalidation::Sets);
                opened_json(&opened)?
            }
            Action::OpenSet { id } => {
                let active = backend.draft(None)?;
                let opened = backend.open_set(&id, (&active.set_id, active.revision))?;
                ui_dispatched = self.send_ui(UiCommand::OpenSet { id });
                invalidation.push(Invalidation::Sets);
                opened_json(&opened)?
            }
            Action::RenameSet { id, name } => {
                let summary = backend.rename_set(&id, &name)?;
                invalidation.push(Invalidation::Sets);
                summary_json(&summary)
            }
            Action::DeleteSet { id } => {
                let opened = backend.delete_set(&id)?;
                invalidation.push(Invalidation::Sets);
                opened_json(&opened)?
            }
            Action::SetTracks { set_id, track_ids } => {
                let mut draft = backend.draft(set_id.as_deref())?;
                draft.track_ids = track_ids;
                invalidation.push(Invalidation::Sets);
                draft_json(&backend.save_draft(draft)?)?
            }
            Action::UpdateTransition {
                set_id,
                from_track,
                to_track,
                bars,
                preset,
                notes,
                rehearsal,
                offset_beats,
            } => {
                let mut draft = backend.draft(set_id.as_deref())?;
                let transition = draft
                    .transitions
                    .entry(format!("{from_track}:{to_track}"))
                    .or_default();
                if let Some(bars) = bars {
                    transition.bars = Some(bars);
                }
                if let Some(preset) = preset {
                    transition.preset = Some(
                        serde_json::from_value(json!(preset))
                            .context("Invalid transition preset")?,
                    );
                }
                if let Some(notes) = notes {
                    transition.notes = notes;
                }
                if let Some(rehearsal) = rehearsal {
                    transition.rehearsal = Some(
                        serde_json::from_value(json!(rehearsal))
                            .context("Invalid rehearsal status")?,
                    );
                }
                if let Some(offset_beats) = offset_beats {
                    transition.offset_beats = Some(offset_beats);
                }
                invalidation.push(Invalidation::Sets);
                draft_json(&backend.save_draft(draft)?)?
            }
            Action::SuggestNext {
                set_id,
                after_index,
                limit,
            } => {
                let draft = backend.draft(set_id.as_deref())?;
                let seed = match after_index {
                    Some(index) => Some(
                        *draft
                            .track_ids
                            .get(index)
                            .context("Track index out of range")?,
                    ),
                    None => draft.seed(),
                };
                let suggestions = backend.suggestions(
                    Some(&draft.set_id),
                    SuggestionRequest {
                        seed,
                        limit,
                        ..Default::default()
                    },
                )?;
                let suggestions: Vec<_> = suggestions
                    .into_iter()
                    .map(|track| {
                        json!({
                            "track_id": track.track_id,
                            "source_id": track.source_id,
                            "title": track.title,
                            "artist": track.artist,
                            "bpm": track.bpm,
                            "key": track.key,
                            "loudness": track.loudness,
                            "analysis_available": track.analysis_available,
                            "cue_count": track.cue_count,
                        })
                    })
                    .collect();
                json!({ "suggestions": suggestions, "gaps": self.gaps(Some(&draft.set_id))? })
            }
            Action::SetGaps { set_id } => self.gaps(set_id.as_deref())?,
            Action::PreviewPlay { track } => {
                ui_dispatched = self.send_ui(UiCommand::PreviewPlay { track });
                Value::Null
            }
            Action::PreviewPause => {
                ui_dispatched = self.send_ui(UiCommand::PreviewPause);
                Value::Null
            }
            Action::ShowTab { tab } => {
                ui_dispatched = self.send_ui(UiCommand::ShowTab { tab });
                Value::Null
            }
            Action::SelectTrack { track } => {
                ui_dispatched = self.send_ui(UiCommand::SelectTrack { track });
                Value::Null
            }
            Action::LiveStatus
            | Action::DeckLoad { .. }
            | Action::DeckTransport { .. }
            | Action::DeckControls { .. }
            | Action::Crossfader { .. }
            | Action::HeadphoneCue { .. }
            | Action::StartDrill { .. }
            | Action::RecordAttempt { .. }
            | Action::ListAttempts { .. }
            | Action::GetAttempt { .. }
            | Action::ReviewAttempt { .. }
            | Action::ListLearnVideos
            | Action::SaveLearnVideo { .. }
            | Action::UpdateLearnVideo { .. }
            | Action::RemoveLearnVideo { .. }
            | Action::DecomposeMix { .. }
            | Action::GetMixDecomposition { .. }
            | Action::MatchAudioLibrary { .. }
            | Action::SendMixToSet { .. } => {
                let _ = ui_dispatched;
                anyhow::bail!("action not implemented")
            }
        };
        self.invalidate(&invalidation);
        Ok(ActionOutcome {
            data,
            invalidation,
            ui_dispatched,
        })
    }

    fn gaps(&self, set_id: Option<&str>) -> Result<Value> {
        let gaps: Vec<_> = self
            .backend
            .gaps(set_id)?
            .into_iter()
            .map(|gap| {
                json!({
                    "kind": match gap.kind {
                        GapKind::File => "file",
                        GapKind::Analysis => "analysis",
                    },
                    "track_id": gap.track_id,
                    "title": gap.title,
                    "missing": gap.missing,
                })
            })
            .collect();
        Ok(json!(gaps))
    }
}

fn track_json(track: &Track) -> Value {
    json!({
        "id": track.id,
        "filename": track.filename,
        "folder": track.folder,
        "ext": track.ext,
        "size": track.size,
        "added_at": track.added_at,
        "title": track.title,
        "artist": track.artist,
        "duration": track.duration,
        "bitrate": track.bitrate,
        "favorite": track.favorite,
        "playlists": track.playlists,
        "pending_delete": track.pending_delete,
    })
}

fn draft_json(draft: &Draft) -> Result<Value> {
    let mut value = serde_json::to_value(draft)?;
    value["set_id"] = json!(draft.set_id);
    value["name"] = json!(draft.name);
    Ok(value)
}

fn summary_json(set: &SetSummary) -> Value {
    json!({
        "id": set.id,
        "name": set.name,
        "track_count": set.track_count,
        "updated_at": set.updated_at,
    })
}

fn opened_json(opened: &OpenedSet) -> Result<Value> {
    Ok(json!({
        "draft": draft_json(&opened.draft)?,
        "sets": opened.sets.as_ref().map(|sets| sets.iter().map(summary_json).collect::<Vec<_>>()),
    }))
}

#[cfg(test)]
mod tests;
