-- Chats the household keeps behind a PIN: their items stay out of the library, search, map and calendar.
ALTER TABLE chats ADD COLUMN protected INTEGER NOT NULL DEFAULT 0;
