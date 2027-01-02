-- Schéma de la première version du relais, gardé pour essayer sa reprise.
CREATE TABLE IF NOT EXISTS devices (
    id TEXT PRIMARY KEY,
    token_sha256 BLOB NOT NULL UNIQUE,
    paired_at INTEGER NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS messages (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    recipient TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    sender TEXT NOT NULL,
    message_id TEXT NOT NULL,
    envelope_sha256 BLOB NOT NULL,
    envelope BLOB,
    size INTEGER NOT NULL,
    received_at INTEGER NOT NULL,
    acknowledged_at INTEGER,
    UNIQUE (recipient, sender, message_id)
) STRICT;
CREATE INDEX IF NOT EXISTS pending_messages
    ON messages (recipient, seq) WHERE acknowledged_at IS NULL;
