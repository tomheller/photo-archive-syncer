-- Average brightness (0-255) of a photo's thumbnail, to find accidental black frames. NULL = not measured yet.
ALTER TABLE assets ADD COLUMN luma REAL;
