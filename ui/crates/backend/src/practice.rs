use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};

use crate::Backend;
use crate::library::{LearnChapter, LearnKind, LearnStatus, LearnVideo};
use crate::model::TrackId;
use crate::store::now;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttemptMode {
    #[default]
    Drill,
    RunThrough,
    Free,
}

impl AttemptMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Drill => "drill",
            Self::RunThrough => "run_through",
            Self::Free => "free",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "drill" => Some(Self::Drill),
            "run_through" | "run-through" | "runthrough" => Some(Self::RunThrough),
            "free" => Some(Self::Free),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttemptRating {
    Landed,
    NeedsWork,
    Clash,
    #[default]
    Unrated,
}

impl AttemptRating {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Landed => "landed",
            Self::NeedsWork => "needs_work",
            Self::Clash => "clash",
            Self::Unrated => "unrated",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "landed" | "works" => Some(Self::Landed),
            "needs_work" | "needs-work" => Some(Self::NeedsWork),
            "clash" => Some(Self::Clash),
            "unrated" => Some(Self::Unrated),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Attempt {
    pub id: i64,
    pub set_id: Option<String>,
    pub from_track_id: Option<TrackId>,
    pub to_track_id: Option<TrackId>,
    pub mode: AttemptMode,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub wav_path: Option<String>,
    pub rating: AttemptRating,
    pub summary: String,
    pub low_clash_bars: f64,
    pub beat_phase_error_ms: Option<f64>,
    pub entry_bar_offset: Option<f64>,
    pub gain_delta_db: Option<f64>,
    pub notes: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NewAttempt {
    pub started_at: Option<i64>,
    pub set_id: Option<String>,
    pub from_track_id: Option<TrackId>,
    pub to_track_id: Option<TrackId>,
    pub mode: AttemptMode,
    pub notes: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AttemptDiagnostics {
    pub rating: AttemptRating,
    pub summary: String,
    pub low_clash_bars: f64,
    pub beat_phase_error_ms: Option<f64>,
    pub entry_bar_offset: Option<f64>,
    pub gain_delta_db: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AttemptEvent {
    pub id: i64,
    pub attempt_id: i64,
    pub time_sec: f64,
    pub bar: Option<f64>,
    pub deck: u8,
    pub kind: String,
    pub value: f64,
    pub extra: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewAttemptEvent {
    pub time_sec: f64,
    pub bar: Option<f64>,
    pub deck: u8,
    pub kind: String,
    pub value: f64,
    pub extra: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackFingerprint {
    pub track_id: TrackId,
    pub version: u32,
    pub hop_sec: f64,
    pub frame_count: usize,
    pub chroma: Vec<u8>,
    pub flux: Vec<u8>,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MixSegment {
    pub idx: usize,
    pub start_sec: f64,
    pub end_sec: Option<f64>,
    pub title: String,
    pub artist: String,
    pub transition_kind: String,
    pub transition_bars: Option<u8>,
    pub coaching_note: String,
    pub matched_track_id: Option<TrackId>,
    pub match_score: Option<f32>,
    pub match_offset_sec: Option<f64>,
    pub bpm: Option<f64>,
    pub key_label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MixDecomposition {
    pub video_id: String,
    pub title: String,
    pub channel: Option<String>,
    pub duration: Option<u64>,
    pub segments: Vec<MixSegment>,
}

const ATTEMPT_COLUMNS: &str = "id,set_id,from_track_id,to_track_id,mode,started_at,ended_at,
    wav_path,rating,summary,low_clash_bars,beat_phase_error_ms,entry_bar_offset,gain_delta_db,notes";
const FINGERPRINT_COLUMNS: &str = "track_id,version,hop_sec,frame_count,chroma,flux,updated_at";
const SEGMENT_COLUMNS: &str =
    "idx,start_sec,end_sec,m.title,artist,transition_kind,transition_bars,
    coaching_note,matched_track_id,match_score,match_offset_sec,bpm,key_label";

impl Backend {
    pub fn create_attempt(&self, input: &NewAttempt) -> Result<Attempt> {
        let store = self.store.lock().unwrap();
        Ok(store.conn.query_row(
            &format!(
                "INSERT INTO attempts(set_id,from_track_id,to_track_id,mode,started_at,notes)
                 VALUES(?,?,?,?,?,?) RETURNING {ATTEMPT_COLUMNS}"
            ),
            params![
                input.set_id,
                input.from_track_id,
                input.to_track_id,
                input.mode.as_str(),
                input.started_at.unwrap_or_else(now),
                input.notes
            ],
            read_attempt,
        )?)
    }

    pub fn finish_attempt(
        &self,
        attempt_id: i64,
        wav_path: Option<&str>,
        diagnostics: &AttemptDiagnostics,
    ) -> Result<Attempt> {
        let store = self.store.lock().unwrap();
        Ok(store.conn.query_row(
            &format!(
                "UPDATE attempts SET ended_at=?,wav_path=?,rating=?,summary=?,low_clash_bars=?,
                 beat_phase_error_ms=?,entry_bar_offset=?,gain_delta_db=?
                 WHERE id=? RETURNING {ATTEMPT_COLUMNS}"
            ),
            params![
                now(),
                wav_path,
                diagnostics.rating.as_str(),
                diagnostics.summary,
                diagnostics.low_clash_bars,
                diagnostics.beat_phase_error_ms,
                diagnostics.entry_bar_offset,
                diagnostics.gain_delta_db,
                attempt_id
            ],
            read_attempt,
        )?)
    }

    pub fn record_attempt_events(
        &self,
        attempt_id: i64,
        events: &[NewAttemptEvent],
    ) -> Result<usize> {
        let mut store = self.store.lock().unwrap();
        let tx = store.conn.transaction()?;
        {
            let mut insert = tx.prepare(
                "INSERT INTO attempt_events(attempt_id,time_sec,bar,deck,kind,value,extra)
                 VALUES(?,?,?,?,?,?,?)",
            )?;
            for event in events {
                insert.execute(params![
                    attempt_id,
                    event.time_sec,
                    event.bar,
                    event.deck,
                    event.kind,
                    event.value,
                    event.extra
                ])?;
            }
        }
        tx.commit()?;
        Ok(events.len())
    }

    pub fn list_attempts(&self, limit: usize) -> Result<Vec<Attempt>> {
        let store = self.store.lock().unwrap();
        let mut query = store.conn.prepare(&format!(
            "SELECT {ATTEMPT_COLUMNS} FROM attempts ORDER BY started_at DESC,id DESC LIMIT ?"
        ))?;
        Ok(query
            .query_map([i64::try_from(limit).unwrap_or(i64::MAX)], read_attempt)?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn get_attempt(&self, attempt_id: i64) -> Result<Option<(Attempt, Vec<AttemptEvent>)>> {
        let store = self.store.lock().unwrap();
        let Some(attempt) = store
            .conn
            .query_row(
                &format!("SELECT {ATTEMPT_COLUMNS} FROM attempts WHERE id=?"),
                [attempt_id],
                read_attempt,
            )
            .optional()?
        else {
            return Ok(None);
        };
        let mut query = store.conn.prepare(
            "SELECT id,time_sec,bar,deck,kind,value,extra FROM attempt_events
             WHERE attempt_id=? ORDER BY time_sec,id",
        )?;
        let events = query
            .query_map([attempt_id], |row| {
                Ok(AttemptEvent {
                    id: row.get(0)?,
                    attempt_id,
                    time_sec: row.get(1)?,
                    bar: row.get(2)?,
                    deck: row.get(3)?,
                    kind: row.get(4)?,
                    value: row.get(5)?,
                    extra: row.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Some((attempt, events)))
    }

    pub fn update_attempt_notes(
        &self,
        attempt_id: i64,
        rating: Option<AttemptRating>,
        notes: Option<&str>,
    ) -> Result<Attempt> {
        let store = self.store.lock().unwrap();
        Ok(store.conn.query_row(
            &format!(
                "UPDATE attempts SET rating=COALESCE(?,rating),notes=COALESCE(?,notes)
                 WHERE id=? RETURNING {ATTEMPT_COLUMNS}"
            ),
            params![rating.map(AttemptRating::as_str), notes, attempt_id],
            read_attempt,
        )?)
    }

    pub fn upsert_track_fingerprint(&self, fp: &TrackFingerprint) -> Result<()> {
        self.store.lock().unwrap().conn.execute(
            &format!(
                "INSERT INTO track_fingerprints({FINGERPRINT_COLUMNS}) VALUES(?,?,?,?,?,?,?)
                 ON CONFLICT(track_id) DO UPDATE SET version=excluded.version,
                 hop_sec=excluded.hop_sec,frame_count=excluded.frame_count,chroma=excluded.chroma,
                 flux=excluded.flux,updated_at=excluded.updated_at"
            ),
            params![
                fp.track_id,
                fp.version,
                fp.hop_sec,
                fp.frame_count,
                fp.chroma,
                fp.flux,
                fp.updated_at
            ],
        )?;
        Ok(())
    }

    pub fn get_track_fingerprint(&self, track_id: TrackId) -> Result<Option<TrackFingerprint>> {
        let store = self.store.lock().unwrap();
        Ok(store
            .conn
            .query_row(
                &format!("SELECT {FINGERPRINT_COLUMNS} FROM track_fingerprints WHERE track_id=?"),
                [track_id],
                read_fingerprint,
            )
            .optional()?)
    }

    pub fn list_track_fingerprints(&self) -> Result<Vec<TrackFingerprint>> {
        let store = self.store.lock().unwrap();
        let mut query = store.conn.prepare(&format!(
            "SELECT {FINGERPRINT_COLUMNS} FROM track_fingerprints ORDER BY track_id"
        ))?;
        Ok(query
            .query_map([], read_fingerprint)?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn replace_mix_decomposition(
        &self,
        video_id: &str,
        segments: &[MixSegment],
    ) -> Result<Vec<MixSegment>> {
        let mut store = self.store.lock().unwrap();
        let tx = store.conn.transaction()?;
        tx.execute(
            "DELETE FROM mix_decompositions WHERE video_id=?",
            [video_id],
        )?;
        {
            let mut insert = tx.prepare(
                "INSERT INTO mix_decompositions(video_id,idx,start_sec,end_sec,title,artist,
                 transition_kind,transition_bars,coaching_note,matched_track_id,match_score,
                 match_offset_sec,bpm,key_label) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
            )?;
            for segment in segments {
                insert.execute(params![
                    video_id,
                    segment.idx,
                    segment.start_sec,
                    segment.end_sec,
                    segment.title,
                    segment.artist,
                    segment.transition_kind,
                    segment.transition_bars,
                    segment.coaching_note,
                    segment.matched_track_id,
                    segment.match_score,
                    segment.match_offset_sec,
                    segment.bpm,
                    segment.key_label
                ])?;
            }
        }
        let saved = read_segments(&tx, video_id)?;
        tx.commit()?;
        Ok(saved)
    }

    pub fn get_mix_decomposition(&self, video_id: &str) -> Result<Vec<MixSegment>> {
        read_segments(&self.store.lock().unwrap().conn, video_id)
    }

    pub fn list_mix_decompositions(&self) -> Result<Vec<MixDecomposition>> {
        let store = self.store.lock().unwrap();
        let mut query = store.conn.prepare(&format!(
            "SELECT {SEGMENT_COLUMNS},v.video_id,v.title,v.channel,v.duration
             FROM mix_decompositions m JOIN learn_videos v ON v.video_id=m.video_id
             ORDER BY v.video_id,m.idx"
        ))?;
        let mut rows = query.query([])?;
        let mut mixes: Vec<MixDecomposition> = Vec::new();
        while let Some(row) = rows.next()? {
            let video_id: String = row.get(13)?;
            let segment = read_segment(row)?;
            match mixes.last_mut().filter(|mix| mix.video_id == video_id) {
                Some(mix) => mix.segments.push(segment),
                None => mixes.push(MixDecomposition {
                    video_id,
                    title: row.get(14)?,
                    channel: row.get(15)?,
                    duration: row.get(16)?,
                    segments: vec![segment],
                }),
            }
        }
        Ok(mixes)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn learn_add_manual(
        &self,
        video_id: &str,
        title: &str,
        channel: Option<&str>,
        duration: Option<u64>,
        kind: LearnKind,
        notes: &str,
        chapters: &[LearnChapter],
    ) -> Result<LearnVideo> {
        let store = self.store.lock().unwrap();
        Ok(store.conn.query_row(
            "INSERT INTO learn_videos(video_id,title,channel,duration,kind,notes,chapters,sort,added_at)
             VALUES(?,?,?,?,?,?,?,(SELECT COALESCE(MAX(sort),0)+1 FROM learn_videos),?)
             ON CONFLICT(video_id) DO UPDATE SET title=excluded.title,channel=excluded.channel,
             duration=excluded.duration,kind=excluded.kind,notes=excluded.notes,chapters=excluded.chapters
             RETURNING topic,status,position",
            params![video_id, title, channel, duration, kind.as_str(), notes, serde_json::to_string(chapters)?, now()],
            |row| Ok(LearnVideo {
                video_id: video_id.to_owned(),
                title: title.to_owned(),
                channel: channel.map(str::to_owned),
                duration,
                kind,
                topic: row.get(0)?,
                status: LearnStatus::parse(&row.get::<_, String>(1)?)
                    .ok_or(rusqlite::Error::InvalidQuery)?,
                notes: notes.to_owned(),
                chapters: chapters.to_vec(),
                position: row.get(2)?,
            }),
        )?)
    }
}

fn read_attempt(row: &Row<'_>) -> rusqlite::Result<Attempt> {
    Ok(Attempt {
        id: row.get(0)?,
        set_id: row.get(1)?,
        from_track_id: row.get(2)?,
        to_track_id: row.get(3)?,
        mode: AttemptMode::parse(&row.get::<_, String>(4)?).ok_or(rusqlite::Error::InvalidQuery)?,
        started_at: row.get(5)?,
        ended_at: row.get(6)?,
        wav_path: row.get(7)?,
        rating: row
            .get::<_, Option<String>>(8)?
            .as_deref()
            .and_then(AttemptRating::parse)
            .unwrap_or_default(),
        summary: row.get(9)?,
        low_clash_bars: row.get(10)?,
        beat_phase_error_ms: row.get(11)?,
        entry_bar_offset: row.get(12)?,
        gain_delta_db: row.get(13)?,
        notes: row.get(14)?,
    })
}

fn read_fingerprint(row: &Row<'_>) -> rusqlite::Result<TrackFingerprint> {
    Ok(TrackFingerprint {
        track_id: row.get(0)?,
        version: row.get(1)?,
        hop_sec: row.get(2)?,
        frame_count: row.get(3)?,
        chroma: row.get(4)?,
        flux: row.get(5)?,
        updated_at: row.get(6)?,
    })
}

fn read_segments(conn: &Connection, video_id: &str) -> Result<Vec<MixSegment>> {
    let mut query = conn.prepare(&format!(
        "SELECT {SEGMENT_COLUMNS} FROM mix_decompositions m WHERE video_id=? ORDER BY idx"
    ))?;
    Ok(query
        .query_map([video_id], read_segment)?
        .collect::<rusqlite::Result<_>>()?)
}

fn read_segment(row: &Row<'_>) -> rusqlite::Result<MixSegment> {
    Ok(MixSegment {
        idx: row.get(0)?,
        start_sec: row.get(1)?,
        end_sec: row.get(2)?,
        title: row.get(3)?,
        artist: row.get(4)?,
        transition_kind: row.get(5)?,
        transition_bars: row.get(6)?,
        coaching_note: row.get(7)?,
        matched_track_id: row.get(8)?,
        match_score: row.get(9)?,
        match_offset_sec: row.get(10)?,
        bpm: row.get(11)?,
        key_label: row.get(12)?,
    })
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::library::LearnPatch;

    #[test]
    fn practice_migration_and_attempts_roundtrip() -> Result<()> {
        let backend = Backend::open_in_memory()?;
        {
            let store = backend.store.lock().unwrap();
            let version: u32 = store
                .conn
                .pragma_query_value(None, "user_version", |row| row.get(0))?;
            assert_eq!(version, 2);
            let count: u32 = store.conn.query_row(
                "SELECT count(*) FROM sqlite_schema WHERE type='table' AND name IN
                 ('attempts','attempt_events','track_fingerprints','mix_decompositions','learn_videos')",
                [], |row| row.get(0),
            )?;
            assert_eq!(count, 5);
        }
        let track_id = backend.register_audio_file(Path::new("/library/first.wav"))?;
        let attempt = backend.create_attempt(&NewAttempt {
            set_id: Some("set-a".into()),
            from_track_id: Some(track_id),
            mode: AttemptMode::RunThrough,
            notes: "Bass swap".into(),
            ..Default::default()
        })?;
        assert_eq!(attempt.rating, AttemptRating::Unrated);
        assert_eq!(attempt.ended_at, None);
        let late = NewAttemptEvent {
            time_sec: 10.5,
            bar: Some(6.0),
            deck: 2,
            kind: "eq_low".into(),
            value: 0.55,
            extra: Some("incoming".into()),
        };
        let early = NewAttemptEvent {
            time_sec: 0.0,
            bar: None,
            deck: 1,
            kind: "play".into(),
            value: 1.0,
            extra: None,
        };
        assert_eq!(
            backend.record_attempt_events(attempt.id, &[late.clone(), early])?,
            2
        );
        let invalid = NewAttemptEvent {
            deck: 3,
            ..late.clone()
        };
        assert!(
            backend
                .record_attempt_events(attempt.id, &[late.clone(), invalid])
                .is_err()
        );

        let finished = backend.finish_attempt(
            attempt.id,
            Some("take.wav"),
            &AttemptDiagnostics {
                rating: AttemptRating::Clash,
                summary: "Low clash on bars 5–8.".into(),
                low_clash_bars: 4.0,
                beat_phase_error_ms: Some(20.0),
                entry_bar_offset: Some(1.5),
                gain_delta_db: Some(-3.0),
            },
        )?;
        let reviewed = backend.update_attempt_notes(
            attempt.id,
            Some(AttemptRating::Landed),
            Some("Try again"),
        )?;
        assert!(finished.ended_at.unwrap() >= attempt.started_at);
        assert_eq!(finished.wav_path.as_deref(), Some("take.wav"));
        assert_eq!(finished.low_clash_bars, 4.0);
        assert_eq!(finished.beat_phase_error_ms, Some(20.0));
        assert_eq!(finished.entry_bar_offset, Some(1.5));
        assert_eq!(finished.gain_delta_db, Some(-3.0));
        assert_eq!(reviewed.rating, AttemptRating::Landed);
        assert_eq!(reviewed.notes, "Try again");
        assert_eq!(reviewed.summary, finished.summary);
        assert_eq!(reviewed.set_id, attempt.set_id);
        assert_eq!(reviewed.from_track_id, Some(track_id));
        assert_eq!(reviewed.mode, AttemptMode::RunThrough);
        let (saved, events) = backend.get_attempt(attempt.id)?.unwrap();
        assert_eq!(saved, reviewed);
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].kind, "play");
        assert_eq!(
            events[1],
            AttemptEvent {
                id: events[1].id,
                attempt_id: saved.id,
                time_sec: late.time_sec,
                bar: late.bar,
                deck: late.deck,
                kind: late.kind,
                value: late.value,
                extra: late.extra,
            }
        );
        let newer = backend.create_attempt(&NewAttempt::default())?;
        assert_eq!(backend.list_attempts(1)?, vec![newer]);
        assert!(backend.list_attempts(0)?.is_empty());
        assert!(backend.get_attempt(-1)?.is_none());
        Ok(())
    }

    #[test]
    fn fingerprints_and_manual_mix_roundtrip() -> Result<()> {
        let backend = Backend::open_in_memory()?;
        let track_id = backend.register_audio_file(Path::new("/library/first.wav"))?;
        let mut fingerprint = TrackFingerprint {
            track_id,
            version: 1,
            hop_sec: 0.1,
            frame_count: 1,
            chroma: vec![3; 12],
            flux: vec![0],
            updated_at: 10,
        };
        assert!(backend.get_track_fingerprint(track_id)?.is_none());
        backend.upsert_track_fingerprint(&fingerprint)?;
        assert_eq!(
            backend.get_track_fingerprint(track_id)?,
            Some(fingerprint.clone())
        );
        fingerprint.updated_at += 1;
        fingerprint.chroma[0] = 200;
        backend.upsert_track_fingerprint(&fingerprint)?;
        assert_eq!(backend.list_track_fingerprints()?, vec![fingerprint]);

        let chapters = [LearnChapter {
            start: 12,
            title: "First".into(),
        }];
        backend.learn_add_manual("mix", "My set", None, None, LearnKind::Set, "", &[])?;
        backend.learn_update(
            "mix",
            LearnPatch {
                status: Some(LearnStatus::Watching),
                position: Some(10),
                ..Default::default()
            },
        )?;
        let video = backend.learn_add_manual(
            "mix",
            "Second take",
            Some("DJ"),
            Some(180),
            LearnKind::Set,
            "Tracklist",
            &chapters,
        )?;
        assert_eq!(video.chapters, chapters);
        assert_eq!(video.notes, "Tracklist");
        assert_eq!(video.status, LearnStatus::Watching);
        assert_eq!(video.position, 10);
        assert_eq!(backend.learn_queue()?.videos, vec![video]);
        backend.learn_add_manual("other", "Other set", None, None, LearnKind::Set, "", &[])?;
        let mut segment = MixSegment {
            idx: 0,
            start_sec: 12.0,
            end_sec: Some(180.0),
            title: "First".into(),
            artist: "Artist".into(),
            transition_kind: "16-bar bass swap".into(),
            transition_bars: Some(16),
            coaching_note: "Cut the Low.".into(),
            matched_track_id: Some(track_id),
            match_score: Some(0.875),
            match_offset_sec: Some(3.0),
            bpm: Some(126.0),
            key_label: Some("8A".into()),
        };
        let original = [segment.clone()];
        assert_eq!(
            backend.replace_mix_decomposition("mix", &original)?,
            original
        );
        backend.replace_mix_decomposition("other", &original)?;
        segment.title = "Changed".into();
        assert!(
            backend
                .replace_mix_decomposition("mix", &[segment.clone(), segment.clone()])
                .is_err()
        );
        assert_eq!(backend.get_mix_decomposition("mix")?, original);
        let revised = [segment];
        assert_eq!(backend.replace_mix_decomposition("mix", &revised)?, revised);
        assert_eq!(backend.get_mix_decomposition("mix")?, revised);
        assert_eq!(
            backend.list_mix_decompositions()?[0],
            MixDecomposition {
                video_id: "mix".into(),
                title: "Second take".into(),
                channel: Some("DJ".into()),
                duration: Some(180),
                segments: revised.to_vec(),
            }
        );
        backend.replace_mix_decomposition("mix", &[])?;
        assert!(backend.get_mix_decomposition("mix")?.is_empty());
        assert_eq!(backend.get_mix_decomposition("other")?, original);
        Ok(())
    }
}
