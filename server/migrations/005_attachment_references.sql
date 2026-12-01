-- A missing or incomplete note revision is never proof of a zero-reference object.
CREATE TABLE attachment_note_index (
    user_id TEXT NOT NULL,
    note_id TEXT NOT NULL,
    revision INTEGER NOT NULL CHECK(revision>0),
    complete INTEGER NOT NULL CHECK(complete IN (0,1)),
    PRIMARY KEY(user_id,note_id),
    FOREIGN KEY(user_id,note_id) REFERENCES notes(user_id,id) ON DELETE CASCADE
) WITHOUT ROWID;

CREATE TABLE attachment_note_refs (
    user_id TEXT NOT NULL,
    note_id TEXT NOT NULL,
    digest TEXT NOT NULL CHECK(length(digest)=64 AND digest NOT GLOB '*[^0123456789abcdef]*'),
    PRIMARY KEY(user_id,note_id,digest),
    FOREIGN KEY(user_id,note_id) REFERENCES attachment_note_index(user_id,note_id) ON DELETE CASCADE
) WITHOUT ROWID;

CREATE INDEX attachment_note_refs_by_digest ON attachment_note_refs(user_id,digest,note_id);
