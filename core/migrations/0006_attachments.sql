-- Metadata publishes one exact private generation. The source file is never stored.
CREATE TABLE attachment_objects (
    digest TEXT PRIMARY KEY CHECK(length(digest)=64 AND digest NOT GLOB '*[^0123456789abcdef]*'),
    generation TEXT NOT NULL UNIQUE,
    mime TEXT NOT NULL CHECK(mime IN ('image/jpeg','image/png')),
    size INTEGER NOT NULL CHECK(size BETWEEN 1 AND 3145728),
    width INTEGER NOT NULL CHECK(width BETWEEN 1 AND 2048),
    height INTEGER NOT NULL CHECK(height BETWEEN 1 AND 2048)
) WITHOUT ROWID;

CREATE TABLE attachment_insert_receipts (
    request_id TEXT PRIMARY KEY,
    fingerprint TEXT NOT NULL,
    note_id TEXT NOT NULL,
    generation INTEGER NOT NULL,
    may_shift_color INTEGER NOT NULL CHECK(may_shift_color IN (0,1))
) WITHOUT ROWID;

-- The raw note never serves as the searchable column. One derivation result
-- supplies the exact-match projection, trigram FTS and reference membership.
DROP TRIGGER notes_insert;
DROP TRIGGER notes_delete;
DROP TRIGGER notes_update;
-- Retire the old index by renaming its metadata. Dropping a large FTS table
-- here could reclaim all of its pages inside the first-open transaction.
ALTER TABLE notes_fts RENAME TO notes_fts_before_v6;
CREATE TABLE note_projection (
    rowid INTEGER PRIMARY KEY,
    value TEXT NOT NULL,
    content TEXT GENERATED ALWAYS AS (json_extract(value, '$.content')) VIRTUAL,
    complete INTEGER GENERATED ALWAYS AS (json_extract(value, '$.complete')) VIRTUAL
);
CREATE INDEX note_projection_incomplete ON note_projection(complete) WHERE complete=0;
CREATE TABLE note_attachment_refs (
    note_rowid INTEGER NOT NULL,
    digest TEXT NOT NULL,
    PRIMARY KEY(note_rowid,digest)
) WITHOUT ROWID;
CREATE INDEX note_attachment_by_digest ON note_attachment_refs(digest,note_rowid);
CREATE VIEW note_search AS
  SELECT n.rowid,coalesce(p.content,n.content) AS content
  FROM notes n LEFT JOIN note_projection p ON p.rowid=n.rowid;
CREATE VIRTUAL TABLE notes_fts USING fts5(content,content='note_search',content_rowid='rowid',tokenize='trigram');

-- A range for pre-existing rows and a sparse overlay for notes touched by
-- live writes ahead of the range cursor. Both survive interruption. A new
-- empty database does not enter the backfill state.
CREATE TABLE note_search_backfill (
  singleton INTEGER PRIMARY KEY CHECK (singleton=1),
  through_rowid INTEGER,
  ceiling_rowid INTEGER NOT NULL
);
CREATE TABLE note_search_early (rowid INTEGER PRIMARY KEY);
INSERT INTO note_search_backfill SELECT 1,NULL,max(rowid) FROM notes HAVING max(rowid) IS NOT NULL;

CREATE TRIGGER projection_insert AFTER INSERT ON note_projection BEGIN
  INSERT INTO note_attachment_refs SELECT new.rowid,value FROM json_each(new.value,'$.digests');
END;
CREATE TRIGGER projection_delete AFTER DELETE ON note_projection BEGIN
  DELETE FROM note_attachment_refs WHERE note_rowid=old.rowid;
END;
-- Ordinary notes have no projection row. Explicitly filter NULL instead of
-- OR IGNORE, which can be overridden by the caller's conflict policy in an
-- SQLite trigger. Incomplete notes have an explicit empty search string.
CREATE TRIGGER notes_insert AFTER INSERT ON notes BEGIN
  INSERT INTO note_projection(rowid,value)
    SELECT new.rowid,value FROM (SELECT memo_note_projection_v1(new.content) AS value LIMIT 1) WHERE value IS NOT NULL;
  INSERT INTO notes_fts(rowid,content) SELECT rowid,content FROM note_search WHERE rowid=new.rowid;
  INSERT INTO note_search_early(rowid)
    SELECT new.rowid FROM note_search_backfill WHERE new.rowid<=ceiling_rowid AND (through_rowid IS NULL OR through_rowid<new.rowid);
END;
CREATE TRIGGER notes_delete AFTER DELETE ON notes BEGIN
  INSERT INTO notes_fts(notes_fts,rowid,content)
    SELECT 'delete',old.rowid,coalesce((SELECT content FROM note_projection WHERE rowid=old.rowid),old.content)
    WHERE NOT EXISTS (SELECT 1 FROM note_search_backfill WHERE old.rowid<=ceiling_rowid AND (through_rowid IS NULL OR through_rowid<old.rowid))
          OR EXISTS (SELECT 1 FROM note_search_early WHERE rowid=old.rowid);
  DELETE FROM note_projection WHERE rowid=old.rowid;
  DELETE FROM note_search_early WHERE rowid=old.rowid;
END;
CREATE TRIGGER notes_update AFTER UPDATE OF content ON notes WHEN old.content IS NOT new.content BEGIN
  INSERT INTO notes_fts(notes_fts,rowid,content)
    SELECT 'delete',old.rowid,coalesce((SELECT content FROM note_projection WHERE rowid=old.rowid),old.content)
    WHERE NOT EXISTS (SELECT 1 FROM note_search_backfill WHERE old.rowid<=ceiling_rowid AND (through_rowid IS NULL OR through_rowid<old.rowid))
          OR EXISTS (SELECT 1 FROM note_search_early WHERE rowid=old.rowid);
  DELETE FROM note_projection WHERE rowid=old.rowid;
  INSERT INTO note_projection(rowid,value)
    SELECT new.rowid,value FROM (SELECT memo_note_projection_v1(new.content) AS value LIMIT 1) WHERE value IS NOT NULL;
  INSERT INTO notes_fts(rowid,content) SELECT rowid,content FROM note_search WHERE rowid=new.rowid;
  INSERT INTO note_search_early(rowid)
    SELECT new.rowid FROM note_search_backfill WHERE new.rowid<=ceiling_rowid AND (through_rowid IS NULL OR through_rowid<new.rowid)
          AND NOT EXISTS (SELECT 1 FROM note_search_early WHERE rowid=new.rowid);
END;
