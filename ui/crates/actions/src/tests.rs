use std::path::Path;
use std::sync::Mutex;

use dj_backend::analysis::Source;
use dj_backend::analysis_write::AnalysisPayload;

use super::*;

#[derive(Default)]
struct Recorder {
    commands: Mutex<Vec<UiCommand>>,
    scopes: Mutex<Vec<Invalidation>>,
    queued: Mutex<Vec<TrackId>>,
}

impl UiControl for Recorder {
    fn send(&self, command: UiCommand) -> bool {
        self.commands.lock().unwrap().push(command);
        true
    }
}

impl Invalidator for Recorder {
    fn invalidate(&self, scopes: &[Invalidation]) {
        self.scopes.lock().unwrap().extend_from_slice(scopes);
    }
}

impl AnalysisEnqueuer for Recorder {
    fn enqueue(&self, tracks: &[TrackId]) -> usize {
        self.queued.lock().unwrap().extend_from_slice(tracks);
        tracks.len()
    }
}

#[test]
fn library_reads_and_analysis_edits() -> Result<()> {
    let backend = Arc::new(Backend::open_in_memory()?);
    let recorded = Arc::new(Recorder::default());
    let dispatch = Dispatcher::new(
        backend.clone(),
        recorded.clone(),
        recorded.clone(),
        recorded.clone(),
    );
    let kick = backend.register_audio_file(Path::new("Deep Kick.wav"))?;
    let bass = backend.register_audio_file(Path::new("Bass.wav"))?;
    backend.write_analysis(
        kick,
        &Source::Rekordbox,
        &AnalysisPayload {
            bpm: Some(124.0),
            key: Some("8A".into()),
            phrases: vec![AnalysisPhrase {
                start: 0.0,
                end: 8.0,
                label: "Imported".into(),
                kind: 1,
                mood: 2,
            }],
            ..Default::default()
        },
    )?;
    let source = backend.create_playlist("Source")?;
    let destination = backend.create_playlist("Destination")?;

    let library = dispatch.dispatch(Action::LibrarySummary)?;
    assert_eq!(library.data["track_count"], 2);
    assert!(library.invalidation.is_empty());

    let membership = dispatch.dispatch(Action::PlaylistMembership {
        playlist: source,
        tracks: vec![kick, bass],
        add: true,
    })?;
    assert_eq!(membership.data["changed"], 2);
    let moved = dispatch.dispatch(Action::MoveTracks {
        from: Some(source),
        to: destination,
        tracks: vec![kick],
    })?;
    assert_eq!(moved.data, json!({ "added": 1, "removed": 1 }));
    let found = dispatch.dispatch(Action::SearchTracks {
        query: Some("KICK".into()),
        playlist_id: Some(destination),
        key: Some("8a".into()),
        bpm_min: Some(124.0),
        bpm_max: Some(125.0),
        limit: Some(1),
    })?;
    assert_eq!(found.data.as_array().unwrap().len(), 1);
    assert_eq!(found.data[0]["id"], kick);
    assert_eq!(found.data[0]["playlists"], json!([destination]));

    let queued = dispatch.dispatch(Action::AnalyzeTracks { tracks: None })?;
    assert_eq!(queued.data["enqueued"], 2);
    assert_eq!(recorded.queued.lock().unwrap().len(), 2);

    dispatch.dispatch(Action::EditSections {
        track: kick,
        sections: vec![SectionInput {
            start: 0.0,
            end: 10.0,
            label: "Intro".into(),
            kind: 1,
            mood: 2,
        }],
    })?;
    dispatch.dispatch(Action::EditSections {
        track: kick,
        sections: vec![SectionInput {
            start: 10.0,
            end: 20.0,
            label: "Breakdown".into(),
            kind: 3,
            mood: 2,
        }],
    })?;
    let details = dispatch.dispatch(Action::TrackDetails { track: kick })?;
    assert_eq!(details.data["track"]["title"], "Deep Kick");
    assert_eq!(
        details.data["analysis"]["phrases"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(details.data["analysis"]["phrases"][0]["label"], "Breakdown");
    assert_eq!(details.data["analysis"]["bpm"], 124.0);
    assert_eq!(details.data["analysis"]["key"], "8A");
    assert_eq!(details.data["analysis"]["beat_count"], 0);
    assert_eq!(
        recorded.scopes.lock().unwrap().as_slice(),
        [
            Invalidation::Library,
            Invalidation::Library,
            Invalidation::Analysis {
                tracks: recorded.queued.lock().unwrap().clone()
            },
            Invalidation::Analysis { tracks: vec![kick] },
            Invalidation::Analysis { tracks: vec![kick] },
        ],
    );
    Ok(())
}

#[test]
fn saved_set_lifecycle_and_ui_commands() -> Result<()> {
    let backend = Arc::new(Backend::open_in_memory()?);
    let recorded = Arc::new(Recorder::default());
    let dispatch = Dispatcher::new(
        backend.clone(),
        recorded.clone(),
        recorded.clone(),
        Arc::new(NoopAnalysis),
    );
    let first = backend.register_audio_file(Path::new("First.wav"))?;
    let second = backend.register_audio_file(Path::new("Second.wav"))?;
    let initial = dispatch.dispatch(Action::GetSet { set_id: None })?.data["set_id"]
        .as_str()
        .unwrap()
        .to_owned();

    let created = dispatch.dispatch(Action::CreateSet {
        name: "Friday".into(),
        from_current: None,
    })?;
    let set_id = created.data["draft"]["set_id"].as_str().unwrap().to_owned();
    dispatch.dispatch(Action::SetTracks {
        set_id: Some(set_id.clone()),
        track_ids: vec![first, second],
    })?;
    dispatch.dispatch(Action::UpdateTransition {
        set_id: Some(set_id.clone()),
        from_track: first,
        to_track: second,
        bars: Some(8),
        preset: Some("bass-swap".into()),
        notes: Some("Bring in the bass".into()),
        rehearsal: Some("works".into()),
        offset_beats: Some(0.5),
    })?;
    let saved = dispatch.dispatch(Action::GetSet { set_id: None })?.data;
    assert_eq!(saved["trackIds"], json!([first, second]));
    assert_eq!(
        saved["transitions"][format!("{first}:{second}")],
        json!({
            "bars": 8,
            "preset": "bass-swap",
            "notes": "Bring in the bass",
            "rehearsal": "works",
            "offsetBeats": 0.5,
            "practiced": false,
        }),
    );
    assert_eq!(
        dispatch
            .dispatch(Action::SetGaps { set_id: None })?
            .data
            .as_array()
            .unwrap()
            .len(),
        2
    );
    dispatch.dispatch(Action::RenameSet {
        id: set_id.clone(),
        name: "Saturday".into(),
    })?;
    assert!(
        dispatch
            .dispatch(Action::ListSets)?
            .data
            .as_array()
            .unwrap()
            .iter()
            .any(|set| set["id"] == set_id && set["name"] == "Saturday")
    );
    let opened = dispatch.dispatch(Action::OpenSet {
        id: initial.clone(),
    })?;
    assert_eq!(opened.data["draft"]["set_id"], initial);
    assert!(opened.ui_dispatched);
    dispatch.dispatch(Action::DeleteSet { id: set_id })?;
    assert_eq!(
        dispatch
            .dispatch(Action::ListSets)?
            .data
            .as_array()
            .unwrap()
            .len(),
        1
    );

    for action in [
        Action::PreviewPlay { track: first },
        Action::PreviewPause,
        Action::ShowTab { tab: Tab::Library },
        Action::SelectTrack { track: second },
    ] {
        assert!(dispatch.dispatch(action)?.ui_dispatched);
    }
    assert_eq!(
        recorded.commands.lock().unwrap().as_slice(),
        [
            UiCommand::OpenSet { id: initial },
            UiCommand::PreviewPlay { track: first },
            UiCommand::PreviewPause,
            UiCommand::ShowTab { tab: Tab::Library },
            UiCommand::SelectTrack { track: second },
        ],
    );
    assert_eq!(
        recorded.scopes.lock().unwrap().as_slice(),
        vec![Invalidation::Sets; 6]
    );
    Ok(())
}

#[test]
fn destructive_external_actions_cannot_be_deserialized() {
    for name in [
        "apply_rekordbox",
        "apply_fs",
        "delete_files",
        "stage_deletes",
    ] {
        assert!(serde_json::from_value::<Action>(json!({ "action": name })).is_err());
    }
}
