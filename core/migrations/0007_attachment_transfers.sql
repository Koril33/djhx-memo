CREATE TABLE attachment_transfers (
    digest TEXT NOT NULL CHECK(length(digest)=64 AND digest NOT GLOB '*[^0123456789abcdef]*'),
    direction TEXT NOT NULL CHECK(direction IN ('upload','download')),
    demand INTEGER NOT NULL CHECK(demand>0),
    attempts INTEGER NOT NULL DEFAULT 0,
    retry_at INTEGER NOT NULL DEFAULT 0,
    blocked INTEGER NOT NULL DEFAULT 0 CHECK(blocked IN (0,1)),
    PRIMARY KEY(digest,direction)
) WITHOUT ROWID;
CREATE INDEX attachment_transfers_ready ON attachment_transfers(blocked,retry_at,direction);

CREATE TABLE attachment_observations (
    digest TEXT PRIMARY KEY CHECK(length(digest)=64 AND digest NOT GLOB '*[^0123456789abcdef]*'),
    epoch TEXT NOT NULL,
    observed_at INTEGER NOT NULL,
    present INTEGER NOT NULL CHECK(present IN (0,1))
) WITHOUT ROWID;
