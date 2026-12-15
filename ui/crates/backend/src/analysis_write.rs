use std::path::Path;

use anyhow::Result;
use rusqlite::{OptionalExtension, params};

use crate::Backend;
use crate::analysis::{
    AnalysisBeat, AnalysisPhrase, KeySegment, Loudness, Source, TrackBrainMeta, f32_to_blob,
    winning_source,
};
use crate::model::TrackId;

#[derive(Debug, Clone)]
pub struct CurvePayload {
    pub kind: &'static str,
    pub rate: Option<f64>,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RekordboxLayers {
    pub beats: bool,
    pub phrases: bool,
    pub key: bool,
    pub curves: bool,
}

#[derive(Debug, Clone, Default)]
pub struct AnalysisPayload {
    pub duration: Option<f64>,
    pub bpm: Option<f64>,
    pub key: Option<String>,
    pub beats: Vec<AnalysisBeat>,
    pub phrases: Vec<AnalysisPhrase>,
    pub keys: Vec<KeySegment>,
    pub loudness: Option<Loudness>,
    pub curves: Vec<CurvePayload>,
    pub track_brain: Option<TrackBrainMeta>,
}

impl Backend {
    pub fn write_analysis(
        &self,
        track: TrackId,
        source: &Source,
        payload: &AnalysisPayload,
    ) -> Result<()> {
        let mut store = self.store.lock().unwrap();
        let tx = store.conn.transaction()?;
        if let Some(duration) = payload.duration.filter(|d| d.is_finite() && *d > 0.0) {
            tx.execute(
                "UPDATE tracks SET duration=COALESCE(duration, ?2) WHERE id=?1",
                params![track, duration],
            )?;
        }
        if !payload.beats.is_empty() {
            tx.execute(
                "DELETE FROM beats WHERE track_id=?1 AND source=?2",
                params![track, source],
            )?;
            let mut insert = tx.prepare(
                "INSERT INTO beats(track_id,source,idx,time,bar_beat,bpm) VALUES(?1,?2,?3,?4,?5,?6)",
            )?;
            for (idx, beat) in payload.beats.iter().enumerate() {
                insert.execute(params![
                    track,
                    source,
                    idx as i64,
                    beat.time,
                    beat.beat,
                    beat.bpm
                ])?;
            }
        }
        if !payload.phrases.is_empty() {
            tx.execute(
                "DELETE FROM sections WHERE track_id=?1 AND source=?2",
                params![track, source],
            )?;
            let mut insert = tx.prepare(
                r#"INSERT INTO sections(track_id,source,idx,start,"end",label,kind,mood) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)"#,
            )?;
            for (idx, phrase) in payload.phrases.iter().enumerate() {
                insert.execute(params![
                    track,
                    source,
                    idx as i64,
                    phrase.start,
                    phrase.end,
                    phrase.label,
                    phrase.kind,
                    phrase.mood
                ])?;
            }
        }
        if !payload.keys.is_empty() {
            tx.execute(
                "DELETE FROM key_segments WHERE track_id=?1 AND source=?2",
                params![track, source],
            )?;
            let mut insert = tx.prepare(
                r#"INSERT INTO key_segments(track_id,source,idx,start,"end",key) VALUES(?1,?2,?3,?4,?5,?6)"#,
            )?;
            for (idx, segment) in payload.keys.iter().enumerate() {
                insert.execute(params![
                    track,
                    source,
                    idx as i64,
                    segment.start,
                    segment.end,
                    segment.key
                ])?;
            }
        }
        if let Some(loudness) = payload.loudness {
            tx.execute(
                "INSERT INTO loudness(track_id,source,integrated_lufs,peak_db)
                 VALUES(?1,?2,?3,?4)
                 ON CONFLICT(track_id,source) DO UPDATE SET
                   integrated_lufs=excluded.integrated_lufs,
                   peak_db=excluded.peak_db",
                params![track, source, loudness.integrated_lufs, loudness.peak_db],
            )?;
        }
        if !payload.curves.is_empty() {
            let mut upsert = tx.prepare(
                "INSERT INTO curves(track_id,source,kind,rate,data)
                 VALUES(?1,?2,?3,?4,?5)
                 ON CONFLICT(track_id,source,kind) DO UPDATE SET
                   rate=excluded.rate,
                   data=excluded.data",
            )?;
            for curve in &payload.curves {
                upsert.execute(params![track, source, curve.kind, curve.rate, curve.data])?;
            }
        }
        if payload.bpm.is_some() || payload.key.is_some() {
            tx.execute(
                "INSERT INTO track_info(track_id,source,bpm,key)
                 VALUES(?1,?2,?3,?4)
                 ON CONFLICT(track_id,source) DO UPDATE SET
                   bpm=COALESCE(excluded.bpm,track_info.bpm),
                   key=COALESCE(excluded.key,track_info.key)",
                params![track, source, payload.bpm, payload.key],
            )?;
        }
        if let Some(tb) = &payload.track_brain {
            let vibes_json = serde_json::to_string(&tb.vibes).unwrap_or_else(|_| "{}".into());
            let magic_cues_json =
                serde_json::to_string(&tb.magic_cues).unwrap_or_else(|_| "[]".into());
            let match_out = f32_to_blob(&tb.match_out);
            let match_in = f32_to_blob(&tb.match_in);
            tx.execute(
                "INSERT INTO track_brain_v3(
                    track_id, source, energy_1_10, vibes_json, primary_camelot,
                    second_key, second_camelot, second_key_conf, a4_tuning_hz, cents_offset,
                    automix_in, automix_out, vocal_pct, kick_pct, magic_cues_json,
                    vocal_curve, kick_curve, match_out, match_in
                 ) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)
                 ON CONFLICT(track_id, source) DO UPDATE SET
                    energy_1_10=excluded.energy_1_10,
                    vibes_json=excluded.vibes_json,
                    primary_camelot=excluded.primary_camelot,
                    second_key=excluded.second_key,
                    second_camelot=excluded.second_camelot,
                    second_key_conf=excluded.second_key_conf,
                    a4_tuning_hz=excluded.a4_tuning_hz,
                    cents_offset=excluded.cents_offset,
                    automix_in=excluded.automix_in,
                    automix_out=excluded.automix_out,
                    vocal_pct=excluded.vocal_pct,
                    kick_pct=excluded.kick_pct,
                    magic_cues_json=excluded.magic_cues_json,
                    vocal_curve=excluded.vocal_curve,
                    kick_curve=excluded.kick_curve,
                    match_out=excluded.match_out,
                    match_in=excluded.match_in",
                params![
                    track,
                    source,
                    tb.energy_1_10,
                    vibes_json,
                    tb.primary_camelot,
                    tb.second_key,
                    tb.second_camelot,
                    tb.second_key_conf,
                    tb.a4_tuning_hz,
                    tb.cents_offset,
                    tb.automix_in_sec,
                    tb.automix_out_sec,
                    tb.vocal_pct,
                    tb.kick_pct,
                    magic_cues_json,
                    tb.vocal_curve_6hz,
                    tb.kick_curve_6hz,
                    match_out,
                    match_in,
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn track_loudness(&self, track: TrackId) -> Result<Option<Loudness>> {
        let store = self.store.lock().unwrap();
        Ok(store
            .conn
            .query_row(
                &format!(
                    "SELECT integrated_lufs,peak_db FROM loudness WHERE track_id=?1 AND source={}",
                    winning_source("loudness", "?1", "")
                ),
                [track],
                |r| {
                    Ok(Loudness {
                        integrated_lufs: r.get(0)?,
                        peak_db: r.get(1)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn rekordbox_layers(&self, track: TrackId) -> Result<RekordboxLayers> {
        let store = self.store.lock().unwrap();
        let row = store.conn.query_row(
            "SELECT
                EXISTS(SELECT 1 FROM beats WHERE track_id=?1 AND source='rekordbox'),
                EXISTS(SELECT 1 FROM sections WHERE track_id=?1 AND source='rekordbox'),
                EXISTS(SELECT 1 FROM key_segments WHERE track_id=?1 AND source='rekordbox')
                    OR EXISTS(SELECT 1 FROM track_info WHERE track_id=?1 AND source='rekordbox' AND key IS NOT NULL AND TRIM(key)!=''),
                EXISTS(SELECT 1 FROM curves WHERE track_id=?1 AND source='rekordbox' AND kind='low')",
            [track],
            |r| {
                Ok(RekordboxLayers {
                    beats: r.get(0)?,
                    phrases: r.get(1)?,
                    key: r.get(2)?,
                    curves: r.get(3)?,
                })
            },
        )?;
        Ok(row)
    }

    pub fn tracks_missing_analysis(&self) -> Result<Vec<TrackId>> {
        let store = self.store.lock().unwrap();
        let mut query = store.conn.prepare(
            "SELECT t.id FROM tracks t
             WHERE t.missing=0
               AND (NOT EXISTS(SELECT 1 FROM beats b WHERE b.track_id=t.id)
                    OR NOT EXISTS(SELECT 1 FROM curves c WHERE c.track_id=t.id AND c.kind='low'))
             ORDER BY t.id",
        )?;
        Ok(query
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn tracks_missing_loudness(&self) -> Result<Vec<TrackId>> {
        let store = self.store.lock().unwrap();
        let mut query = store.conn.prepare(
            "SELECT t.id FROM tracks t
             WHERE t.missing=0
               AND NOT EXISTS(SELECT 1 FROM loudness l WHERE l.track_id=t.id)
             ORDER BY t.id",
        )?;
        Ok(query
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn tracks_missing_track_brain(&self) -> Result<Vec<TrackId>> {
        let store = self.store.lock().unwrap();
        let mut query = store.conn.prepare(
            "SELECT t.id FROM tracks t
             WHERE t.missing=0
               AND NOT EXISTS(SELECT 1 FROM track_brain_v3 tb WHERE tb.track_id=t.id)
             ORDER BY t.id",
        )?;
        Ok(query
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn register_audio_file(&self, path: &Path) -> Result<TrackId> {
        let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let raw_path = canonical.to_string_lossy().into_owned();
        let filename = canonical
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| raw_path.clone());
        let title = canonical
            .file_stem()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| filename.clone());
        let ext = canonical
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase());
        let store = self.store.lock().unwrap();
        store.conn.execute(
            "INSERT INTO tracks(path,filename,ext,title,missing)
             VALUES(?1,?2,?3,?4,0)
             ON CONFLICT(path) DO UPDATE SET missing=0",
            params![raw_path, filename, ext, title],
        )?;
        let id: TrackId = store.conn.query_row(
            "SELECT id FROM tracks WHERE path=?1",
            params![raw_path],
            |r| r.get(0),
        )?;
        Ok(id)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::analysis::AnalysisStatus;

    #[test]
    fn write_analysis_respects_source_precedence_and_updates_loudness() {
        let backend = Backend::open_in_memory().unwrap();
        let id: TrackId = {
            let store = backend.store.lock().unwrap();
            store
                .conn
                .query_row(
                    "INSERT INTO tracks(path,filename,title,duration,missing)
                     VALUES('/tmp/t.wav','t.wav','Test',120.0,0) RETURNING id",
                    [],
                    |r| r.get(0),
                )
                .unwrap()
        };

        let rb = AnalysisPayload {
            duration: Some(120.0),
            bpm: Some(126.0),
            key: Some("7A".into()),
            beats: vec![AnalysisBeat {
                time: 0.5,
                beat: 1,
                bpm: 126.0,
            }],
            phrases: vec![AnalysisPhrase {
                start: 0.0,
                end: 32.0,
                label: "Intro".into(),
                kind: 1,
                mood: 1,
            }],
            keys: vec![KeySegment {
                start: 0.0,
                end: Some(120.0),
                key: "7A".into(),
            }],
            loudness: Some(Loudness {
                integrated_lufs: Some(-10.0),
                peak_db: Some(-0.5),
            }),
            curves: vec![CurvePayload {
                kind: "waveform",
                rate: None,
                data: vec![10, 20, 30],
            }],
            track_brain: None,
        };
        backend.write_analysis(id, &Source::Rekordbox, &rb).unwrap();

        let model = AnalysisPayload {
            duration: Some(120.0),
            bpm: Some(128.0),
            key: Some("8A".into()),
            beats: vec![AnalysisBeat {
                time: 0.48,
                beat: 1,
                bpm: 128.0,
            }],
            phrases: vec![AnalysisPhrase {
                start: 0.0,
                end: 30.0,
                label: "Intro".into(),
                kind: 1,
                mood: 1,
            }],
            keys: vec![KeySegment {
                start: 0.0,
                end: Some(120.0),
                key: "8A".into(),
            }],
            loudness: Some(Loudness {
                integrated_lufs: Some(-8.2),
                peak_db: Some(-0.1),
            }),
            curves: vec![
                CurvePayload {
                    kind: "waveform",
                    rate: None,
                    data: vec![20, 40, 60],
                },
                CurvePayload {
                    kind: "low",
                    rate: Some(25.0),
                    data: vec![50, 60],
                },
                CurvePayload {
                    kind: "mid",
                    rate: Some(25.0),
                    data: vec![40, 50],
                },
                CurvePayload {
                    kind: "high",
                    rate: Some(25.0),
                    data: vec![30, 20],
                },
            ],
            track_brain: None,
        };
        backend
            .write_analysis(id, &Source::Model("1".into()), &model)
            .unwrap();

        let analysis = backend.analysis(id).unwrap();
        assert_eq!(analysis.status, AnalysisStatus::Ready);
        assert!((analysis.beats[0].bpm - 128.0).abs() < 1e-6);
        assert_eq!(analysis.loudness.unwrap().integrated_lufs, Some(-8.2));
        assert_eq!(
            backend.track_loudness(id).unwrap().unwrap().peak_db,
            Some(-0.1)
        );
        assert!(backend.tracks_missing_analysis().unwrap().is_empty());
        assert!(backend.tracks_missing_loudness().unwrap().is_empty());

        let rb_only: TrackId = {
            let store = backend.store.lock().unwrap();
            store
                .conn
                .query_row(
                    "INSERT INTO tracks(path,filename,title,duration,missing)
                     VALUES('/tmp/rb.wav','rb.wav','RB Track',180.0,0) RETURNING id",
                    [],
                    |r| r.get(0),
                )
                .unwrap()
        };
        backend
            .write_analysis(
                rb_only,
                &Source::Rekordbox,
                &AnalysisPayload {
                    bpm: Some(128.0),
                    key: Some("8A".into()),
                    beats: vec![AnalysisBeat {
                        time: 0.5,
                        beat: 1,
                        bpm: 128.0,
                    }],
                    phrases: vec![AnalysisPhrase {
                        start: 0.0,
                        end: 32.0,
                        label: "Intro".into(),
                        kind: 1,
                        mood: 1,
                    }],
                    curves: vec![CurvePayload {
                        kind: "low",
                        rate: Some(150.0),
                        data: vec![10, 20],
                    }],
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(backend.tracks_missing_analysis().unwrap().is_empty());
        assert_eq!(backend.tracks_missing_loudness().unwrap(), vec![rb_only]);
        assert_eq!(
            backend.rekordbox_layers(rb_only).unwrap(),
            RekordboxLayers {
                beats: true,
                phrases: true,
                key: true,
                curves: true,
            }
        );

        let _ = Path::new(":memory:");
    }

    #[test]
    fn track_brain_v3_roundtrip_energy_vibes_and_match_ranking() {
        use crate::analysis::{MagicCue, VibeAxes, camelot_key_shift};

        assert_eq!(camelot_key_shift("8A", "8A"), Some(0));
        assert_eq!(camelot_key_shift("8A", "9A"), Some(0));
        assert_eq!(camelot_key_shift("8A", "8B"), Some(0));
        assert_eq!(camelot_key_shift("8A", "3A"), Some(-1)); // Bbm (-1 st) -> Am
        assert_eq!(camelot_key_shift("8A", "1A"), Some(1));  // G#m (+1 st) -> Am

        let backend = Backend::open_in_memory().unwrap();
        let insert_track = |name: &str| -> TrackId {
            let store = backend.store.lock().unwrap();
            store
                .conn
                .query_row(
                    "INSERT INTO tracks(path,filename,title,duration,missing)
                     VALUES(?1,?2,?3,180.0,0) RETURNING id",
                    params![format!("/tmp/{name}.wav"), format!("{name}.wav"), name],
                    |r| r.get(0),
                )
                .unwrap()
        };
        let a = insert_track("Opener");
        let b_good = insert_track("PerfectNext");
        let c_clash = insert_track("ClashingTrack");

        let mut vec_out = vec![0.0_f32; 256];
        vec_out[0] = 1.0;
        let mut vec_in_good = vec![0.0_f32; 256];
        vec_in_good[0] = 0.95;
        let mut vec_in_bad = vec![0.0_f32; 256];
        vec_in_bad[1] = 1.0;

        let mk_tb = |energy: f32, cam: &str, mo: Vec<f32>, mi: Vec<f32>| TrackBrainMeta {
            energy_1_10: energy,
            vibes: VibeAxes {
                bright: 0.30,
                driving: 0.85,
                hard: 0.72,
                vocal: 0.25,
                electronic: 0.90,
                hypnotic: 0.65,
                percussive: 0.80,
            },
            primary_camelot: cam.into(),
            second_key: Some("C major".into()),
            second_camelot: Some("8B".into()),
            second_key_conf: 0.22,
            a4_tuning_hz: 440.0,
            cents_offset: 0,
            automix_in_sec: 8.0,
            automix_out_sec: 156.0,
            vocal_pct: 18.0,
            kick_pct: 74.0,
            magic_cues: vec![MagicCue {
                slot: 1,
                time_sec: 32.0,
                label: "Drop 1".into(),
                color: 3,
            }],
            vocal_curve_6hz: vec![10, 20, 200],
            kick_curve_6hz: vec![180, 220, 240],
            match_out: mo,
            match_in: mi,
        };

        for (id, bpm, cam, tb) in [
            (a, 128.0, "8A", mk_tb(7.5, "8A", vec_out.clone(), vec_in_good.clone())),
            (b_good, 129.0, "9A", mk_tb(8.2, "9A", vec_out.clone(), vec_in_good)),
            (c_clash, 92.0, "2B", mk_tb(3.0, "2B", vec_out, vec_in_bad)),
        ] {
            backend
                .write_analysis(
                    id,
                    &Source::Model("3".into()),
                    &AnalysisPayload {
                        duration: Some(180.0),
                        bpm: Some(bpm),
                        key: Some(cam.into()),
                        track_brain: Some(tb),
                        ..Default::default()
                    },
                )
                .unwrap();
        }

        let got = backend.analysis(a).unwrap().track_brain.unwrap();
        assert!((got.energy_1_10 - 7.5).abs() < 1e-4);
        assert_eq!(got.magic_cues.len(), 1);
        assert_eq!(got.vocal_curve_6hz, vec![10, 20, 200]);
        assert!(got.vibes.chips().contains(&"Driving"));
        assert!(got.vibes.chips().contains(&"Dark"));

        let all = backend.all_track_energy_vibes().unwrap();
        assert_eq!(all.len(), 3);
        let matches = backend.rank_track_matches(a, 5).unwrap();
        assert_eq!(matches.len(), 2);
        assert_eq!(matches[0].track_id, b_good);
        assert!(matches[0].score > matches[1].score);
    }
}
