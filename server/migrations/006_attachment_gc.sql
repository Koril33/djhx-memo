-- Only a verified offline observation starts grace. Never age existing rows from upload time.
CREATE TABLE attachment_gc_observations (
 user_id TEXT NOT NULL, digest TEXT NOT NULL, generation TEXT NOT NULL, since_ms INTEGER NOT NULL,
 PRIMARY KEY(user_id,digest), FOREIGN KEY(user_id,digest) REFERENCES attachment_objects(user_id,digest) ON DELETE CASCADE
) WITHOUT ROWID;
CREATE TABLE attachment_gc_intents (generation TEXT PRIMARY KEY) WITHOUT ROWID;
CREATE TABLE attachment_gc_clock (singleton INTEGER PRIMARY KEY CHECK(singleton=1), epoch TEXT NOT NULL, last_ms INTEGER NOT NULL);
-- An edit or purge can repair/hide a previously stale index between scans.
-- Check the OLD revision before the normal write updates notes and its index.
CREATE TRIGGER attachment_gc_uncertain BEFORE UPDATE OF rev,content,purged ON notes
WHEN OLD.purged=0 AND NOT EXISTS(SELECT 1 FROM attachment_note_index i WHERE i.user_id=OLD.user_id AND i.note_id=OLD.id AND i.revision=OLD.rev AND i.complete=1)
BEGIN DELETE FROM attachment_gc_observations WHERE user_id=OLD.user_id; END;
CREATE TRIGGER attachment_gc_referenced AFTER INSERT ON attachment_note_refs BEGIN
 DELETE FROM attachment_gc_observations WHERE user_id=NEW.user_id AND digest=NEW.digest;
END;
CREATE TRIGGER attachment_gc_replaced AFTER UPDATE OF generation,invalid ON attachment_objects BEGIN
 DELETE FROM attachment_gc_observations WHERE user_id=NEW.user_id AND digest=NEW.digest;
END;
