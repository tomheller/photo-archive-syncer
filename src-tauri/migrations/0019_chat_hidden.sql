-- A hidden chat's items stay out of the library, search and calendar (they show inside the chat). Replaces the PIN idea.
ALTER TABLE chats RENAME COLUMN protected TO hidden;
