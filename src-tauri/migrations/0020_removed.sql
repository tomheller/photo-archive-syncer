-- What was deleted permanently, so the next sync or import does not bring it back.
-- merged_into = a duplicate that was merged into another copy: if its bytes turn up again they belong to that copy.
-- allowed = the user said deleted items may be imported again. Rows are kept even then, so an asset id is never reused.
CREATE TABLE removed_assets (
  asset_id INTEGER PRIMARY KEY,
  content_hash BLOB NOT NULL UNIQUE,
  merged_into INTEGER REFERENCES assets(id) ON DELETE SET NULL,
  removed_at INTEGER NOT NULL,
  allowed INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX idx_removed_merged ON removed_assets(merged_into) WHERE merged_into IS NOT NULL;
-- Where deleted files were seen, so a phone is not asked for them again on every sync (same key as occurrences).
CREATE TABLE removed_files (
  source_id INTEGER NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
  source_path TEXT NOT NULL,
  source_size INTEGER NOT NULL,
  source_mtime INTEGER NOT NULL,
  PRIMARY KEY (source_id, source_path, source_size, source_mtime)
) WITHOUT ROWID;
