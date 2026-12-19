CREATE TABLE browser_entries (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    token_hash BLOB NOT NULL UNIQUE,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    agent TEXT
);
-- NULL agent denotes an unredeemed invitation. Redemption rotates the digest.
ALTER TABLE owner_sessions ADD COLUMN entry_id INTEGER;
UPDATE owner_sessions SET revoked=1 WHERE program=0;
