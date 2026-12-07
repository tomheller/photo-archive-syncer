-- Local face recognition: which items were scanned, the faces found in them, and the people they were grouped into.
CREATE TABLE face_scans (
  asset_id INTEGER PRIMARY KEY REFERENCES assets(id) ON DELETE CASCADE,
  scanned_at INTEGER NOT NULL
);
CREATE TABLE people (
  id INTEGER PRIMARY KEY,
  name TEXT,
  hidden INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL
);
CREATE TABLE faces (
  id INTEGER PRIMARY KEY,
  asset_id INTEGER NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
  -- the face's box as fractions of the analysed image (0..1), and that image's size, so a crop can be drawn at any scale
  x REAL NOT NULL, y REAL NOT NULL, w REAL NOT NULL, h REAL NOT NULL,
  img_w INTEGER NOT NULL, img_h INTEGER NOT NULL,
  score REAL NOT NULL,
  embedding BLOB NOT NULL,                     -- 128 little-endian f32, unit length
  person_id INTEGER REFERENCES people(id) ON DELETE SET NULL,
  locked INTEGER NOT NULL DEFAULT 0            -- placed by the user: regrouping never moves it
);
CREATE INDEX faces_asset ON faces(asset_id);
CREATE INDEX faces_person ON faces(person_id);
