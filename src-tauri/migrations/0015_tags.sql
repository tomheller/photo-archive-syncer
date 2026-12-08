-- Local image understanding (CLIP): one embedding per picture, automatic tags from a fixed word list, and the
-- embedded word list itself (computed once from the text model).
CREATE TABLE image_embeddings (
  asset_id INTEGER PRIMARY KEY REFERENCES assets(id) ON DELETE CASCADE,
  vec BLOB NOT NULL
);
CREATE TABLE asset_tags (
  asset_id INTEGER NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
  tag TEXT NOT NULL,
  score REAL NOT NULL,
  PRIMARY KEY (asset_id, tag)
);
CREATE INDEX idx_asset_tags_tag ON asset_tags(tag);
CREATE TABLE tag_vocab (tag TEXT PRIMARY KEY, vec BLOB NOT NULL);
