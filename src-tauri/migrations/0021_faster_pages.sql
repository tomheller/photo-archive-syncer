-- A page of the library asked, for each photo, whether it has a WhatsApp copy. Without statistics SQLite answered that by
-- walking every WhatsApp copy each time (seconds per page). With both columns in one index it always looks up the photo.
CREATE INDEX idx_occ_asset_wa ON occurrences(asset_id, wa);
DROP INDEX idx_occ_asset; -- the new one starts with the same column
-- What is not in the trash, already in date order, so a page does not sort the whole library first. The trash index only
-- needs what is in it; covering everything made SQLite prefer it for "not in the trash", which is nearly all.
CREATE INDEX idx_assets_live ON assets(taken_at_utc, id) WHERE trashed_at IS NULL;
DROP INDEX idx_assets_trashed;
CREATE INDEX idx_assets_trashed ON assets(trashed_at) WHERE trashed_at IS NOT NULL;
