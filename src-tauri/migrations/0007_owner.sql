-- Whose phone (or folder) a source is, so "sent by Alex" and "received by Nora" can be told apart.
ALTER TABLE sources ADD COLUMN owner TEXT;
-- "Alex's Pixel 8" and "Alex’s Galaxy" suggest an owner; the user can change it.
UPDATE sources SET owner = trim(substr(name, 1, CASE WHEN instr(name, '''s ') > 0 THEN instr(name, '''s ') - 1 ELSE instr(name, '’s ') - 1 END))
 WHERE kind = 'phone' AND (instr(name, '''s ') > 0 OR instr(name, '’s ') > 0);
