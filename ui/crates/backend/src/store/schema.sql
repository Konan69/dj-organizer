CREATE TABLE IF NOT EXISTS tracks(
  id INTEGER PRIMARY KEY, path TEXT UNIQUE NOT NULL, filename TEXT NOT NULL,
  folder TEXT, ext TEXT, title TEXT, artist TEXT, album TEXT, genre TEXT,
  duration REAL, bitrate INTEGER, size INTEGER, video_id TEXT,
  added_at INTEGER, missing INTEGER DEFAULT 0,
  content_hash TEXT, hash_scope TEXT, hashed_at INTEGER, favorite INTEGER DEFAULT 0);
CREATE INDEX IF NOT EXISTS ix_tracks_vid ON tracks(video_id);
CREATE INDEX IF NOT EXISTS ix_tracks_missing ON tracks(missing);

CREATE TABLE IF NOT EXISTS track_overrides(
  track_hash TEXT PRIMARY KEY, title TEXT, artist TEXT, at INTEGER);

CREATE TABLE IF NOT EXISTS playlists(
  id INTEGER PRIMARY KEY, name TEXT UNIQUE NOT NULL, sort INTEGER DEFAULT 0,
  is_manual INTEGER DEFAULT 0, created_at INTEGER);

CREATE TABLE IF NOT EXISTS memberships(
  playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
  track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  sort INTEGER DEFAULT 0, PRIMARY KEY(playlist_id, track_id));
CREATE INDEX IF NOT EXISTS ix_mem_track ON memberships(track_id);

CREATE TABLE IF NOT EXISTS pending_deletes(
  track_id INTEGER PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE,
  queued_at INTEGER, reason TEXT);

CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT);

CREATE TABLE IF NOT EXISTS ytm_playlists(
  ytm_id TEXT PRIMARY KEY, title TEXT, count INTEGER,
  local_playlist_id INTEGER, fetched_at INTEGER, track_count INTEGER);
CREATE TABLE IF NOT EXISTS ytm_tracks(
  ytm_id TEXT NOT NULL, video_id TEXT, title TEXT, artist TEXT, sort INTEGER,
  unavailable INTEGER DEFAULT 0, PRIMARY KEY(ytm_id, video_id));
CREATE TABLE IF NOT EXISTS ytm_staged(
  video_id TEXT PRIMARY KEY, ytm_id TEXT, local_playlist TEXT, title TEXT,
  artist TEXT, status TEXT DEFAULT 'pending'
    CHECK(status IN ('pending','approved','rejected','downloaded')),
  flags TEXT, staged_at INTEGER);
CREATE INDEX IF NOT EXISTS ix_ytm_staged_playlist ON ytm_staged(local_playlist);
CREATE INDEX IF NOT EXISTS ix_ytm_staged_status ON ytm_staged(status);

CREATE TABLE IF NOT EXISTS track_replacements(
  video_id TEXT PRIMARY KEY, track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE);

CREATE TABLE IF NOT EXISTS learn_videos(
  video_id TEXT PRIMARY KEY, title TEXT NOT NULL, channel TEXT, duration INTEGER,
  kind TEXT NOT NULL DEFAULT 'tutorial' CHECK(kind IN ('tutorial','set')),
  topic TEXT,
  status TEXT NOT NULL DEFAULT 'queued'
    CHECK(status IN ('queued','watching','done','skipped')),
  notes TEXT NOT NULL DEFAULT '',
  chapters TEXT,
  position INTEGER NOT NULL DEFAULT 0,
  sort INTEGER DEFAULT 0, added_at INTEGER, watched_at INTEGER);
CREATE INDEX IF NOT EXISTS ix_learn_status ON learn_videos(status);
CREATE INDEX IF NOT EXISTS ix_learn_kind ON learn_videos(kind);

CREATE TABLE IF NOT EXISTS ops(
  id INTEGER PRIMARY KEY, at INTEGER NOT NULL, kind TEXT NOT NULL,
  playlist TEXT, to_playlist TEXT,
  track_hash TEXT, track_path TEXT, track_label TEXT,
  payload TEXT, undone INTEGER DEFAULT 0,
  applied_serato INTEGER DEFAULT 0, applied_rekordbox INTEGER DEFAULT 0,
  applied_fs INTEGER DEFAULT 0);
CREATE INDEX IF NOT EXISTS ix_ops_hash ON ops(track_hash);
CREATE INDEX IF NOT EXISTS ix_ops_at ON ops(at);
CREATE INDEX IF NOT EXISTS ix_tracks_hash ON tracks(content_hash);

CREATE TABLE IF NOT EXISTS track_info(
  track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  source TEXT NOT NULL, source_id TEXT,
  rating INTEGER, color TEXT, genre TEXT, album TEXT, label TEXT, remixer TEXT,
  year INTEGER, comment TEXT, bpm REAL, key TEXT, added_at INTEGER, play_count INTEGER,
  analysis_path TEXT,
  PRIMARY KEY(track_id, source));
CREATE INDEX IF NOT EXISTS ix_track_info_source_id ON track_info(source, source_id);

CREATE TABLE IF NOT EXISTS tags(
  id INTEGER PRIMARY KEY, parent_id INTEGER REFERENCES tags(id) ON DELETE CASCADE,
  name TEXT NOT NULL, sort INTEGER NOT NULL DEFAULT 0,
  source TEXT NOT NULL, source_id TEXT, UNIQUE(source, source_id));
CREATE TABLE IF NOT EXISTS track_tags(
  track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  tag_id INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
  sort INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY(track_id, tag_id));

CREATE TABLE IF NOT EXISTS cues(
  track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  source TEXT NOT NULL, idx INTEGER NOT NULL, source_id TEXT,
  kind TEXT NOT NULL CHECK(kind IN ('hot','memory')), slot INTEGER,
  start REAL NOT NULL, end REAL, label TEXT, comment TEXT, color INTEGER,
  PRIMARY KEY(track_id, source, idx)) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS beats(
  track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  source TEXT NOT NULL, idx INTEGER NOT NULL,
  time REAL NOT NULL, bar_beat INTEGER NOT NULL, bpm REAL NOT NULL,
  PRIMARY KEY(track_id, source, idx)) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS sections(
  track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  source TEXT NOT NULL, idx INTEGER NOT NULL,
  start REAL NOT NULL, end REAL NOT NULL, label TEXT NOT NULL,
  kind INTEGER NOT NULL, mood INTEGER NOT NULL,
  PRIMARY KEY(track_id, source, idx)) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS key_segments(
  track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  source TEXT NOT NULL, idx INTEGER NOT NULL,
  start REAL NOT NULL, end REAL, key TEXT NOT NULL,
  PRIMARY KEY(track_id, source, idx)) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS loudness(
  track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  source TEXT NOT NULL, integrated_lufs REAL, peak_db REAL,
  PRIMARY KEY(track_id, source));

CREATE TABLE IF NOT EXISTS curves(
  track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  source TEXT NOT NULL,
  kind TEXT NOT NULL CHECK(kind IN ('waveform','low','mid','high','energy')),
  rate REAL, data BLOB NOT NULL,
  PRIMARY KEY(track_id, source, kind)) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS lessons(
  id TEXT PRIMARY KEY, video_id TEXT REFERENCES learn_videos(video_id) ON DELETE CASCADE,
  payload TEXT NOT NULL, updated INTEGER NOT NULL);

CREATE TABLE IF NOT EXISTS track_brain_v3(
  track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  source TEXT NOT NULL,
  energy_1_10 REAL NOT NULL DEFAULT 5.0,
  vibes_json TEXT NOT NULL DEFAULT '{}',
  primary_camelot TEXT NOT NULL DEFAULT '',
  second_key TEXT,
  second_camelot TEXT,
  second_key_conf REAL NOT NULL DEFAULT 0.0,
  a4_tuning_hz REAL NOT NULL DEFAULT 440.0,
  cents_offset INTEGER NOT NULL DEFAULT 0,
  automix_in REAL NOT NULL DEFAULT 0.0,
  automix_out REAL NOT NULL DEFAULT 0.0,
  vocal_pct REAL NOT NULL DEFAULT 0.0,
  kick_pct REAL NOT NULL DEFAULT 0.0,
  magic_cues_json TEXT NOT NULL DEFAULT '[]',
  vocal_curve BLOB NOT NULL DEFAULT X'',
  kick_curve BLOB NOT NULL DEFAULT X'',
  match_out BLOB NOT NULL DEFAULT X'',
  match_in BLOB NOT NULL DEFAULT X'',
  PRIMARY KEY(track_id, source)) WITHOUT ROWID;
