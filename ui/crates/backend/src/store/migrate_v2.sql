CREATE TABLE IF NOT EXISTS attempts(
  id INTEGER PRIMARY KEY,
  set_id TEXT,
  from_track_id INTEGER REFERENCES tracks(id) ON DELETE SET NULL,
  to_track_id INTEGER REFERENCES tracks(id) ON DELETE SET NULL,
  mode TEXT NOT NULL DEFAULT 'drill' CHECK(mode IN ('drill','run_through','free')),
  started_at INTEGER NOT NULL,
  ended_at INTEGER,
  wav_path TEXT,
  rating TEXT CHECK(rating IN ('landed','needs_work','clash','unrated')),
  summary TEXT NOT NULL DEFAULT '',
  low_clash_bars REAL NOT NULL DEFAULT 0.0,
  beat_phase_error_ms REAL,
  entry_bar_offset REAL,
  gain_delta_db REAL,
  notes TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS ix_attempts_started ON attempts(started_at DESC);
CREATE INDEX IF NOT EXISTS ix_attempts_pair ON attempts(from_track_id, to_track_id);

CREATE TABLE IF NOT EXISTS attempt_events(
  id INTEGER PRIMARY KEY,
  attempt_id INTEGER NOT NULL REFERENCES attempts(id) ON DELETE CASCADE,
  time_sec REAL NOT NULL,
  bar REAL,
  deck INTEGER NOT NULL CHECK(deck IN (0, 1, 2)),
  kind TEXT NOT NULL,
  value REAL NOT NULL DEFAULT 0.0,
  extra TEXT
);
CREATE INDEX IF NOT EXISTS ix_attempt_events_attempt ON attempt_events(attempt_id, time_sec);

CREATE TABLE IF NOT EXISTS track_fingerprints(
  track_id INTEGER PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE,
  version INTEGER NOT NULL DEFAULT 1,
  hop_sec REAL NOT NULL,
  frame_count INTEGER NOT NULL,
  chroma BLOB NOT NULL,
  flux BLOB NOT NULL,
  updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS mix_decompositions(
  id INTEGER PRIMARY KEY,
  video_id TEXT NOT NULL REFERENCES learn_videos(video_id) ON DELETE CASCADE,
  idx INTEGER NOT NULL,
  start_sec REAL NOT NULL,
  end_sec REAL,
  title TEXT NOT NULL,
  artist TEXT NOT NULL DEFAULT '',
  transition_kind TEXT NOT NULL DEFAULT '',
  transition_bars INTEGER,
  coaching_note TEXT NOT NULL DEFAULT '',
  matched_track_id INTEGER REFERENCES tracks(id) ON DELETE SET NULL,
  match_score REAL,
  match_offset_sec REAL,
  bpm REAL,
  key_label TEXT,
  UNIQUE(video_id, idx)
);
CREATE INDEX IF NOT EXISTS ix_mix_decomp_video ON mix_decompositions(video_id, idx);
