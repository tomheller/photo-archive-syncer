-- Near-duplicate detection (plan 6.3). Exact duplicates never get here: ingest already links them to one asset.
ALTER TABLE assets ADD COLUMN sig BLOB;  -- 16x16 luminance signature for the confirmation check

CREATE TABLE dup_groups (
  id INTEGER PRIMARY KEY,
  tier TEXT NOT NULL CHECK (tier IN ('exact','very','similar')),
  status TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open','merged','dismissed')),
  max_distance INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL,
  resolved_at INTEGER,
  primary_id INTEGER,
  undo_json TEXT
);
CREATE TABLE dup_members (
  group_id INTEGER NOT NULL REFERENCES dup_groups(id) ON DELETE CASCADE,
  asset_id INTEGER NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
  is_primary INTEGER NOT NULL DEFAULT 0,
  distance INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (group_id, asset_id)
);
CREATE INDEX idx_dup_members_asset ON dup_members(asset_id);
-- "Keep all (not duplicates)": pairs the scan must never propose again. a < b.
CREATE TABLE dup_dismissed (a INTEGER NOT NULL, b INTEGER NOT NULL, PRIMARY KEY (a, b));
