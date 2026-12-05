-- SQLite is a rebuildable index; files in the library are the source of truth.
CREATE TABLE sources (
  id INTEGER PRIMARY KEY,
  kind TEXT NOT NULL CHECK (kind IN ('folder','phone','takeout')),
  name TEXT NOT NULL,
  device_serial TEXT,
  device_model TEXT,
  last_sync_at INTEGER,
  config_json TEXT,
  UNIQUE (kind, name)
);

CREATE TABLE assets (
  id INTEGER PRIMARY KEY,
  kind TEXT NOT NULL CHECK (kind IN ('photo','video')),
  path TEXT NOT NULL,                 -- relative to <library>/originals
  size_bytes INTEGER NOT NULL,
  content_hash BLOB NOT NULL,         -- BLAKE3, 32 bytes
  phash BLOB,
  width INTEGER, height INTEGER, duration_ms INTEGER, orientation INTEGER,
  taken_at_utc INTEGER NOT NULL,      -- unix seconds
  utc_offset_min INTEGER NOT NULL DEFAULT 0,
  taken_at_source TEXT NOT NULL CHECK (taken_at_source IN ('exif','video_meta','filename','mtime','manual')),
  lat REAL, lon REAL, geo_source TEXT,
  place_id INTEGER,
  camera_make TEXT, camera_model TEXT,
  is_favorite INTEGER NOT NULL DEFAULT 0, favorited_at INTEGER,
  trashed_at INTEGER,
  imported_at INTEGER NOT NULL,
  has_thumb INTEGER NOT NULL DEFAULT 0,
  quality_score REAL
);
CREATE UNIQUE INDEX idx_assets_hash ON assets(content_hash);
CREATE INDEX idx_assets_taken ON assets(taken_at_utc);
CREATE INDEX idx_assets_fav ON assets(is_favorite, taken_at_utc);
CREATE INDEX idx_assets_trashed ON assets(trashed_at);

CREATE TABLE chats (
  id INTEGER PRIMARY KEY,
  source_id INTEGER REFERENCES sources(id),
  jid TEXT, display_name TEXT NOT NULL, alias TEXT, is_group INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE occurrences (
  id INTEGER PRIMARY KEY,
  asset_id INTEGER NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
  source_id INTEGER NOT NULL REFERENCES sources(id),
  source_path TEXT NOT NULL,
  source_size INTEGER NOT NULL,
  source_mtime INTEGER NOT NULL,
  chat_id INTEGER REFERENCES chats(id),
  seen_at INTEGER NOT NULL,
  UNIQUE (source_id, source_path, source_size, source_mtime)  -- incremental skip
);
CREATE INDEX idx_occ_asset ON occurrences(asset_id);
CREATE INDEX idx_occ_chat ON occurrences(chat_id);

CREATE TABLE jobs (
  id INTEGER PRIMARY KEY,
  kind TEXT NOT NULL,
  state TEXT NOT NULL CHECK (state IN ('queued','running','done','failed','cancelled','interrupted')),
  progress_done INTEGER NOT NULL DEFAULT 0,
  progress_total INTEGER NOT NULL DEFAULT 0,
  payload_json TEXT,
  summary_json TEXT,
  error TEXT,
  created_at INTEGER NOT NULL,
  finished_at INTEGER
);

CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
