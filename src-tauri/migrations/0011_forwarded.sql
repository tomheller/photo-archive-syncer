-- Whether WhatsApp marked the message as forwarded (NULL = unknown: no chat match, or the backup has no such column).
ALTER TABLE occurrences ADD COLUMN forwarded INTEGER;
