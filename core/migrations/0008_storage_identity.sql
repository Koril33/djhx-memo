CREATE TABLE storage_identity (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    dataset_id TEXT NOT NULL,
    profile_id TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('local', 'account', 'recovery')),
    server_url TEXT,
    user_id TEXT,
    username TEXT,
    identity_revision TEXT NOT NULL,
    source_dataset_id TEXT,
    source_profile_id TEXT,
    CHECK ((server_url IS NULL) = (user_id IS NULL)),
    CHECK ((server_url IS NULL) = (username IS NULL)),
    CHECK ((source_dataset_id IS NOT NULL) = (kind = 'recovery')),
    CHECK ((source_profile_id IS NOT NULL) = (kind = 'recovery'))
) STRICT;
