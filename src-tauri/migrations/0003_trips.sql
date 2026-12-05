-- Trips (plan 6.4). Folder layout carries no meaning: membership lives only here.
CREATE TABLE trips (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  start_utc INTEGER NOT NULL,
  end_utc INTEGER NOT NULL,
  center_lat REAL,
  center_lon REAL,
  auto INTEGER NOT NULL DEFAULT 1,      -- 1 until the user edits it
  locked INTEGER NOT NULL DEFAULT 0,    -- locked trips are never regenerated
  reviewed INTEGER NOT NULL DEFAULT 0,  -- drives the "new trips detected" banner
  cover_id INTEGER,
  places_json TEXT NOT NULL DEFAULT '[]',
  created_at INTEGER NOT NULL
);
-- An asset belongs to at most one trip. inferred = no GPS of its own, attached because its time falls inside the trip.
CREATE TABLE trip_assets (
  trip_id INTEGER NOT NULL REFERENCES trips(id) ON DELETE CASCADE,
  asset_id INTEGER NOT NULL UNIQUE REFERENCES assets(id) ON DELETE CASCADE,
  inferred INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (trip_id, asset_id)
);
CREATE INDEX idx_trip_assets_trip ON trip_assets(trip_id);
-- Removed by the user (or part of a deleted trip): detection must not put them back.
CREATE TABLE trip_excluded (asset_id INTEGER PRIMARY KEY REFERENCES assets(id) ON DELETE CASCADE);
CREATE INDEX idx_assets_geo ON assets(taken_at_utc) WHERE lat IS NOT NULL;
