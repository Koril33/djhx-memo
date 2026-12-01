-- Attachment bytes are not stored in SQLite; a row publishes an exact generation.
CREATE TABLE attachment_objects (
    user_id TEXT NOT NULL REFERENCES users(id),
    digest TEXT NOT NULL CHECK(length(digest)=64 AND digest NOT GLOB '*[^0123456789abcdef]*'),
    generation TEXT NOT NULL UNIQUE,
    mime TEXT NOT NULL CHECK(mime IN ('image/jpeg','image/png')),
    size INTEGER NOT NULL CHECK(size BETWEEN 1 AND 3145728),
    width INTEGER NOT NULL CHECK(width BETWEEN 1 AND 2048),
    height INTEGER NOT NULL CHECK(height BETWEEN 1 AND 2048),
    published_at TEXT NOT NULL,
    invalid INTEGER NOT NULL DEFAULT 0 CHECK(invalid IN (0,1)),
    PRIMARY KEY(user_id,digest)
) WITHOUT ROWID;

CREATE TABLE attachment_storage (
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    root_id TEXT NOT NULL
);
