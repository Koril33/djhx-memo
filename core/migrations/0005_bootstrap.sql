-- Staging is never queried by the product's notes, shadow, search or export APIs.
CREATE TABLE bootstrap_state (singleton INTEGER PRIMARY KEY CHECK(singleton = 1), state TEXT NOT NULL);
CREATE TABLE bootstrap_notes (id TEXT PRIMARY KEY, seq INTEGER NOT NULL UNIQUE, snapshot TEXT NOT NULL);
