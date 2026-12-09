-- Blur measure of a photo's small thumbnail (variance of the Laplacian; higher = sharper). NULL = not measured yet.
ALTER TABLE assets ADD COLUMN sharpness REAL;
