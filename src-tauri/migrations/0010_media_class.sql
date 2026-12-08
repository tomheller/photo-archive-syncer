-- Memes, GIFs, stickers and screenshots, told apart from real photos by cheap signals (see media_class.rs).
-- NULL media_class = an ordinary photo or video. media_class_at NULL = not looked at yet.
-- class_locked = the user decided, so a rescan never changes it.
ALTER TABLE assets ADD COLUMN media_class TEXT CHECK (media_class IN ('gif','sticker','screenshot','meme'));
ALTER TABLE assets ADD COLUMN media_class_at INTEGER;
ALTER TABLE assets ADD COLUMN class_locked INTEGER NOT NULL DEFAULT 0;
CREATE INDEX idx_assets_class ON assets(media_class);
