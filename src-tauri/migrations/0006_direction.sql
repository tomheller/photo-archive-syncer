-- Did the phone's owner send this WhatsApp file (1) or receive it (0)? NULL = not WhatsApp, or unknown.
-- Starts from the folder (WhatsApp puts files you sent in a "Sent" subfolder); a backup's from_me flag overrides it.
ALTER TABLE occurrences ADD COLUMN from_me INTEGER;
UPDATE occurrences SET from_me = CASE WHEN lower(source_path) LIKE '%/sent/%' OR lower(source_path) LIKE 'sent/%' THEN 1 ELSE 0 END WHERE wa = 1;
