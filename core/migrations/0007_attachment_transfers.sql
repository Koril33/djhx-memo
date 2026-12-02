CREATE TABLE attachment_transfers (
    digest TEXT NOT NULL CHECK(length(digest)=64 AND digest NOT GLOB '*[^0123456789abcdef]*'),
    direction TEXT NOT NULL CHECK(direction IN ('upload','download')),
    demand INTEGER NOT NULL CHECK(demand>0),
    attempts INTEGER NOT NULL DEFAULT 0,
    retry_at INTEGER NOT NULL DEFAULT 0,
    blocked INTEGER NOT NULL DEFAULT 0 CHECK(blocked IN (0,1,2)),
    PRIMARY KEY(digest,direction)
) WITHOUT ROWID;

ALTER TABLE bootstrap_notes ADD COLUMN projection TEXT;

-- Upload roots include frozen and authoritative revisions that can differ
-- from the visible note. Check legacy notes directly until their index exists.
-- A numeric character reference can encode any ASCII hex digit.
CREATE VIEW active_attachment_uploads AS
SELECT t.* FROM attachment_transfers t
WHERE t.direction='upload' AND (
    EXISTS(SELECT 1 FROM note_attachment_refs r WHERE r.digest=t.digest)
    OR EXISTS(
        SELECT 1 FROM notes n, json_each(memo_note_projection_v1(n.content),'$.digests') r
        WHERE n.purge_state!='purged' AND (instr(n.content,t.digest)>0 OR instr(n.content,'&#')>0) AND r.value=t.digest
          AND EXISTS(SELECT 1 FROM note_search_backfill)
    )
    OR EXISTS(
        SELECT 1 FROM note_shadows n, json_each(memo_note_projection_v1(json_extract(n.snapshot,'$.content')),'$.digests') r
        WHERE (instr(n.snapshot,t.digest)>0 OR instr(n.snapshot,'&#')>0) AND r.value=t.digest
    )
    OR EXISTS(
        SELECT 1 FROM outbox n, json_each(memo_note_projection_v1(json_extract(n.snapshot,'$.content')),'$.digests') r
        WHERE (instr(n.snapshot,t.digest)>0 OR instr(n.snapshot,'&#')>0) AND r.value=t.digest
    )
);
CREATE INDEX attachment_transfers_ready ON attachment_transfers(blocked,retry_at,direction);

CREATE TABLE attachment_observations (
    digest TEXT PRIMARY KEY CHECK(length(digest)=64 AND digest NOT GLOB '*[^0123456789abcdef]*'),
    epoch TEXT NOT NULL,
    observed_at INTEGER NOT NULL,
    present INTEGER NOT NULL CHECK(present IN (0,1))
) WITHOUT ROWID;
