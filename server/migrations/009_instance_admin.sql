CREATE TABLE instance_admin (
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    username TEXT NOT NULL,
    email TEXT NOT NULL COLLATE NOCASE,
    password_hash TEXT NOT NULL,
    generation TEXT NOT NULL
);
CREATE TABLE admin_claim (
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    digest TEXT NOT NULL,
    epoch TEXT NOT NULL,
    expires_at TEXT NOT NULL
);
CREATE TABLE instance_policy (
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    revision INTEGER NOT NULL CHECK(revision>0),
    name TEXT NOT NULL,
    registration_paused INTEGER NOT NULL CHECK(registration_paused IN (0,1)),
    uploads_paused INTEGER NOT NULL CHECK(uploads_paused IN (0,1)),
    shares_paused INTEGER NOT NULL CHECK(shares_paused IN (0,1)),
    text_only INTEGER NOT NULL CHECK(text_only IN (0,1)),
    quota_mib INTEGER NOT NULL CHECK(quota_mib BETWEEN 1 AND 2560),
    invite_hours INTEGER NOT NULL CHECK(invite_hours BETWEEN 1 AND 720),
    login_failures INTEGER NOT NULL CHECK(login_failures BETWEEN 0 AND 100),
    register_attempts INTEGER NOT NULL CHECK(register_attempts BETWEEN 0 AND 100),
    backup_hours INTEGER NOT NULL CHECK(backup_hours BETWEEN 1 AND 720),
    warning_percent INTEGER NOT NULL CHECK(warning_percent BETWEEN 1 AND 100)
);
INSERT INTO instance_policy VALUES (1,1,'DJHX MEMO',0,0,0,0,30,168,0,0,24,85);
CREATE TABLE account_limits (
    user_id TEXT PRIMARY KEY NOT NULL REFERENCES users(id),
    revision INTEGER NOT NULL DEFAULT 0 CHECK(revision>=0),
    suspended INTEGER NOT NULL DEFAULT 0 CHECK(suspended IN (0,1)),
    quota_mib INTEGER NOT NULL DEFAULT 0 CHECK(quota_mib BETWEEN 0 AND 2560)
);
CREATE TABLE admin_audit (
    id INTEGER PRIMARY KEY,
    occurred_at TEXT NOT NULL,
    actor TEXT NOT NULL,
    action TEXT NOT NULL,
    target TEXT NOT NULL
);
CREATE TABLE admin_reports (
    job TEXT PRIMARY KEY NOT NULL,
    epoch TEXT NOT NULL,
    reported_at TEXT NOT NULL,
    status TEXT NOT NULL,
    last_success TEXT
);
