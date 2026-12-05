-- WhatsApp (plan 4.2). An occurrence is "WhatsApp" when it came from a WhatsApp media folder; its chat may still be unknown ("Unsorted").
ALTER TABLE occurrences ADD COLUMN wa INTEGER NOT NULL DEFAULT 0;
UPDATE occurrences SET wa = 1
 WHERE lower(source_path) LIKE '%/whatsapp/media/%' OR lower(source_path) LIKE '%/whatsapp business/media/%' OR lower(source_path) LIKE '%com.whatsapp%';
CREATE INDEX idx_occ_wa ON occurrences(wa, chat_id);
-- One chat per person or group, across phones: individuals by phone number, groups by group id.
CREATE UNIQUE INDEX idx_chats_jid ON chats(jid) WHERE jid IS NOT NULL;
-- Ids of chats the user merged into another, so a later match does not bring the old one back.
CREATE TABLE chat_jid_alias (jid TEXT PRIMARY KEY, chat_id INTEGER NOT NULL REFERENCES chats(id) ON DELETE CASCADE);
