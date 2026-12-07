ALTER TABLE playlists ADD COLUMN parent_id INTEGER REFERENCES playlists(id) ON DELETE CASCADE;
ALTER TABLE playlists ADD COLUMN kind TEXT NOT NULL DEFAULT 'playlist'
  CHECK(kind IN ('playlist','folder','smart','history'));
ALTER TABLE playlists ADD COLUMN source TEXT;
ALTER TABLE playlists ADD COLUMN source_id TEXT;
ALTER TABLE playlists ADD COLUMN smart_rule TEXT;
ALTER TABLE memberships ADD COLUMN added_at INTEGER;
CREATE UNIQUE INDEX IF NOT EXISTS ix_playlists_source ON playlists(source, source_id);
