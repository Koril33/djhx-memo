CREATE TABLE issued_share_tokens (
    digest TEXT NOT NULL PRIMARY KEY CHECK(length(digest)=64)
);

CREATE TABLE note_share_states (
    user_id TEXT NOT NULL,
    note_id TEXT NOT NULL,
    epoch TEXT NOT NULL,
    version INTEGER NOT NULL CHECK(version>0),
    token TEXT UNIQUE COLLATE BINARY,
    created_at TEXT,
    expires_at TEXT,
    request_id TEXT,
    session_hash TEXT,
    request_hash TEXT,
    PRIMARY KEY(user_id,note_id),
    FOREIGN KEY(user_id,note_id) REFERENCES notes(user_id,id),
    CHECK((token IS NULL AND created_at IS NULL AND expires_at IS NULL) OR
          (token IS NOT NULL AND length(token)=12 AND token NOT GLOB '*[^0-9A-Za-z]*' AND
           created_at IS NOT NULL AND expires_at IS NOT NULL AND expires_at>created_at AND version<9223372036854775807)),
    CHECK((request_id IS NULL AND session_hash IS NULL AND request_hash IS NULL) OR
          (request_id IS NOT NULL AND session_hash IS NOT NULL AND request_hash IS NOT NULL))
);
CREATE INDEX note_shares_account_expiry ON note_share_states(user_id,epoch,expires_at) WHERE token IS NOT NULL;
CREATE INDEX note_shares_expiry ON note_share_states(expires_at) WHERE token IS NOT NULL;

CREATE TRIGGER revoke_share_on_note_delete AFTER UPDATE OF deleted,purged ON notes
WHEN (OLD.deleted=0 AND NEW.deleted=1) OR (OLD.purged=0 AND NEW.purged=1)
BEGIN
    UPDATE note_share_states
    SET version=CASE WHEN version<9223372036854775807 THEN version+1 ELSE version END,
        token=NULL, created_at=NULL, expires_at=NULL, request_id=NULL, session_hash=NULL, request_hash=NULL
    WHERE user_id=NEW.user_id AND note_id=NEW.id;
END;
