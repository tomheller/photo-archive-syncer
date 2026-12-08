-- Where a photo was taken, by name, from its GPS position (offline lookup). NULL = no GPS, or not looked up yet.
ALTER TABLE assets ADD COLUMN place TEXT;
ALTER TABLE assets ADD COLUMN region TEXT;
ALTER TABLE assets ADD COLUMN country TEXT;
