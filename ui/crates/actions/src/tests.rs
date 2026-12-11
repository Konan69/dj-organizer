use std::path::Path;
use std::sync::Mutex;

use backend::analysis::Source;
use backend::analysis_write::AnalysisPayload;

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

#[test]
fn live_dispatch_checks_decks_tracks_and_levels() -> Result<()> {
    let backend = Arc::new(Backend::open_in_memory()?);
    let recorded = Arc::new(Recorder::default());
    let dispatch = Dispatcher::new(
        backend.clone(),
        recorded.clone(),
        recorded.clone(),
        recorded.clone(),
    );
    let from = backend.register_audio_file(Path::new("From.wav"))?;
    let to = backend.register_audio_file(Path::new("To.wav"))?;
    assert_eq!(
        dispatch.dispatch(Action::LiveStatus)?.data,
        json!({"available": false})
    );

    let cases = [
        (
            json!({"action": "deck_load", "deck": 0, "track": from}),
            "deck must be 1 or 2",
        ),
        (
            json!({"action": "deck_load", "deck": 1, "track": -1}),
            "Track not found",
        ),
        (
            json!({"action": "deck_transport", "deck": 3}),
            "deck must be 1 or 2",
        ),
        (
            json!({"action": "deck_controls", "deck": 0}),
            "deck must be 1 or 2",
        ),
        (
            json!({"action": "deck_controls", "deck": 1, "loop_bars": 0}),
            "loop_bars must be at least 1",
        ),
        (
            json!({"action": "crossfader", "value": 1.1}),
            "value must be between 0 and 1",
        ),
        (
            json!({"action": "headphone_cue", "deck": 3, "enabled": true}),
            "deck must be 1 or 2",
        ),
        (
            json!({"action": "headphone_cue", "deck": 1, "enabled": true, "mix": -0.1}),
            "mix must be between 0 and 1",
        ),
        (
            json!({"action": "start_drill", "from_track": from, "to_track": to, "bars": 65}),
            "bars must be between 1 and 64",
        ),
        (
            json!({"action": "start_drill", "from_track": from, "to_track": to, "mode": "unknown"}),
            "Invalid attempt mode",
        ),
        (
            json!({"action": "start_drill", "from_track": from, "to_track": -1}),
            "To track not found",
        ),
    ];
    for (input, error) in cases {
        assert_eq!(
            dispatch
                .dispatch(serde_json::from_value(input)?)
                .unwrap_err()
                .to_string(),
            error
        );
    }
    for field in ["eq_low", "eq_mid", "eq_high", "cfx", "fader"] {
        let mut input = json!({"action": "deck_controls", "deck": 1});
        input[field] = json!(1.1);
        assert_eq!(
            dispatch
                .dispatch(serde_json::from_value(input)?)
                .unwrap_err()
                .to_string(),
            format!("{field} must be between 0 and 1")
        );
    }
    assert!(recorded.commands.lock().unwrap().is_empty());

    let drill = dispatch.dispatch(Action::StartDrill {
        from_track: from,
        to_track: to,
        bars: None,
        preset: None,
        mode: None,
    })?;
    assert!(drill.ui_dispatched);
    assert_eq!(
        drill.data,
        json!({
            "from_track": from, "to_track": to, "bars": 16, "preset": null, "mode": "drill",
        })
    );
    assert_eq!(
        recorded.commands.lock().unwrap().as_slice(),
        [
            UiCommand::StartDrill {
                from_track: from,
                to_track: to,
                bars: 16,
                preset: None,
                mode: "drill".into()
            },
            UiCommand::ShowTab { tab: Tab::Practise },
        ]
    );
    Ok(())
}

#[test]
fn practice_and_learn_dispatch_validate_before_backend_calls() -> Result<()> {
    let dispatch = Dispatcher::new(
        Arc::new(Backend::open_in_memory()?),
        Arc::new(NoopUi),
        Arc::new(NoopInvalidator),
        Arc::new(NoopAnalysis),
    );
    for (input, error) in [
        (
            json!({"action": "record_attempt", "mode": "bad", "events": []}),
            "Invalid attempt mode",
        ),
        (
            json!({"action": "review_attempt", "attempt_id": -1, "rating": "bad"}),
            "Invalid attempt rating",
        ),
        (
            json!({"action": "get_attempt", "attempt_id": -1}),
            "Attempt not found",
        ),
        (
            json!({"action": "save_learn_video", "url": "  "}),
            "url must not be empty",
        ),
        (
            json!({"action": "save_learn_video", "url": "mix", "kind": "bad"}),
            "Invalid Learn kind",
        ),
        (
            json!({"action": "update_learn_video", "video_id": "mix", "status": "bad"}),
            "Invalid Learn status",
        ),
        (
            json!({"action": "match_audio_library", "path": "  "}),
            "path must not be empty",
        ),
        (
            json!({"action": "send_mix_to_set", "video_id": "mix"}),
            "No library tracks matched this mix",
        ),
    ] {
        assert_eq!(
            dispatch
                .dispatch(serde_json::from_value(input)?)
                .unwrap_err()
                .to_string(),
            error
        );
    }
    for input in [
        json!({"action": "list_attempts"}),
        json!({"action": "list_learn_videos"}),
    ] {
        assert_eq!(
            dispatch.dispatch(serde_json::from_value(input)?)?.data,
            json!([])
        );
    }
    assert_eq!(
        dispatch
            .dispatch(Action::GetMixDecomposition {
                video_id: "mix".into()
            })?
            .data,
        json!({"video_id": "mix", "segments": []})
    );
    Ok(())
}

#[test]
fn integrated_attempt_diagnostics_and_mix_to_set_roundtrip() -> Result<()> {
    let backend = Arc::new(Backend::open_in_memory()?);
    let recorded = Arc::new(Recorder::default());
    let dispatch = Dispatcher::new(
        backend.clone(),
        recorded.clone(),
        recorded.clone(),
        Arc::new(NoopAnalysis),
    );
    let track_a = backend.register_audio_file(Path::new("Turn On The Lights.wav"))?;
    let track_b = backend.register_audio_file(Path::new("Crankdat Flip.wav"))?;

    let attempt = dispatch.dispatch(Action::RecordAttempt {
        set_id: None,
        from_track: Some(track_a),
        to_track: Some(track_b),
        mode: Some("drill".into()),
        bpm: Some(128.0),
        planned_bars: Some(16),
        events: vec![
            AttemptEventInput {
                time_sec: 0.0,
                bar: Some(1.0),
                deck: 1,
                kind: "play".into(),
                value: 1.0,
                extra: None,
            },
            AttemptEventInput {
                time_sec: 0.0,
                bar: Some(1.0),
                deck: 1,
                kind: "eq_low".into(),
                value: 0.55,
                extra: None,
            },
            AttemptEventInput {
                time_sec: 7.5,
                bar: Some(5.0),
                deck: 2,
                kind: "play".into(),
                value: 1.0,
                extra: None,
            },
            AttemptEventInput {
                time_sec: 7.5,
                bar: Some(5.0),
                deck: 2,
                kind: "eq_low".into(),
                value: 0.55,
                extra: None,
            },
            AttemptEventInput {
                time_sec: 15.0,
                bar: Some(9.0),
                deck: 1,
                kind: "eq_low".into(),
                value: 0.1,
                extra: None,
            },
        ],
        notes: None,
    })?;
    let attempt_id = attempt.data["attempt"]["id"].as_i64().unwrap();
    assert_eq!(attempt.data["diagnostics"]["rating"], "unrated");
    assert_eq!(attempt.data["event_count"], 5);
    let fetched = dispatch.dispatch(Action::GetAttempt { attempt_id })?;
    assert_eq!(fetched.data["events"].as_array().unwrap().len(), 5);
    let reviewed = dispatch.dispatch(Action::ReviewAttempt {
        attempt_id,
        rating: Some("needs_work".into()),
        notes: Some("Cut low on bar 5".into()),
    })?;
    assert_eq!(reviewed.data["rating"], "needs_work");

    let saved = dispatch.dispatch(Action::SaveLearnVideo {
        url: "https://youtu.be/dQw4w9WgXcQ/".into(),
        kind: Some("set".into()),
        topic: None,
        title: Some("Big Bootie Mix Vol. 24".into()),
        notes: None,
        chapters: Some(vec![
            LearnChapterInput {
                start: 860,
                title: "Fred again.. - Turn On The Lights".into(),
            },
            LearnChapterInput {
                start: 902,
                title: "Crankdat - Crankdat Flip".into(),
            },
            LearnChapterInput {
                start: 948,
                title: "Burna Boy - Last Last".into(),
            },
        ]),
    })?;
    assert_eq!(saved.data["video"]["video_id"], "dQw4w9WgXcQ");
    let decomposed = dispatch.dispatch(Action::DecomposeMix {
        video_id: "dQw4w9WgXcQ".into(),
        audio_path: None,
    })?;
    let segments = decomposed.data["segments"].as_array().unwrap();
    assert_eq!(segments.len(), 3);
    assert_eq!(segments[0]["matched_track_id"], track_a);
    assert_eq!(segments[1]["matched_track_id"], track_b);
    assert!(segments[2]["matched_track_id"].is_null());

    let sent = dispatch.dispatch(Action::SendMixToSet {
        video_id: "dQw4w9WgXcQ".into(),
        set_name: Some("Mix Study".into()),
        set_id: None,
    })?;
    assert_eq!(sent.data["added_tracks"], 2);
    assert_eq!(sent.data["missing_segments"], 1);
    assert_eq!(sent.data["draft"]["trackIds"], json!([track_a, track_b]));
    Ok(())
}
