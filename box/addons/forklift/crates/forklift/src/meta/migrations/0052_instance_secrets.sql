-- Secrets the server generates for itself, such as the session cookie signing
-- key, so every pod sharing this database or a snapshot of it uses the same one.
CREATE TABLE instance_secrets (
    name       TEXT PRIMARY KEY,
    value      TEXT NOT NULL,
    created_at TEXT NOT NULL
);
