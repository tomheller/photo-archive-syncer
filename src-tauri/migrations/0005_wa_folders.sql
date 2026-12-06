-- Folders copied off a phone by hand ("WhatsApp Images", "WhatsApp Video Alex") count as WhatsApp too (same rule as whatsapp::is_whatsapp_path).
UPDATE occurrences SET wa = 1
 WHERE wa = 0 AND (lower(source_path) LIKE '%/whatsapp images%' OR lower(source_path) LIKE '%/whatsapp video%' OR lower(source_path) LIKE '%/whatsapp animated gifs%'
    OR lower(source_path) LIKE 'whatsapp images%' OR lower(source_path) LIKE 'whatsapp video%');
