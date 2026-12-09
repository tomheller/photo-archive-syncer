-- How attractive the picture looks to the CLIP model (0..1), for the photo calendar. NULL = not rated yet (or no embedding).
ALTER TABLE assets ADD COLUMN aesthetic REAL;
