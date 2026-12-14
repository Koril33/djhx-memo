CREATE TABLE instance_preferences (
    key TEXT PRIMARY KEY CHECK(key IN ('site','notify','cleanup','delivery')),
    revision INTEGER NOT NULL CHECK(revision>0),
    value TEXT NOT NULL
);
INSERT INTO instance_preferences VALUES
    ('site',1,'{}'), ('notify',1,'{}'), ('cleanup',1,'{}'), ('delivery',1,'{}');
