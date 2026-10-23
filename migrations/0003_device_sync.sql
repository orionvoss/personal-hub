-- Device provisioning is local-owner controlled; no public enrollment endpoint.
CREATE TABLE devices (
    id TEXT PRIMARY KEY NOT NULL,
    token_hash BLOB NOT NULL UNIQUE CHECK (length(token_hash) = 32),
    revoked INTEGER NOT NULL DEFAULT 0 CHECK (revoked IN (0, 1)),
    acknowledged_cursor INTEGER NOT NULL DEFAULT 0 CHECK (acknowledged_cursor >= 0)
) STRICT;

-- Transitional, non-sensitive protocol records; not a business entity platform.
CREATE TABLE sync_records (
    id TEXT PRIMARY KEY NOT NULL,
    version INTEGER NOT NULL CHECK (version > 0),
    deleted INTEGER NOT NULL CHECK (deleted IN (0, 1)),
    content TEXT,
    CHECK ((deleted = 0 AND content IS NOT NULL) OR (deleted = 1 AND content IS NULL))
) STRICT;

CREATE TABLE sync_changes (
    sequence INTEGER PRIMARY KEY AUTOINCREMENT,
    record_id TEXT NOT NULL REFERENCES sync_records(id),
    version INTEGER NOT NULL CHECK (version > 0),
    deleted INTEGER NOT NULL CHECK (deleted IN (0, 1)),
    content TEXT,
    device_id TEXT NOT NULL REFERENCES devices(id),
    UNIQUE (record_id, version),
    CHECK ((deleted = 0 AND content IS NOT NULL) OR (deleted = 1 AND content IS NULL))
) STRICT;

CREATE TABLE sync_requests (
    device_id TEXT NOT NULL REFERENCES devices(id),
    request_id TEXT NOT NULL,
    request_json TEXT NOT NULL,
    response_status INTEGER NOT NULL CHECK (response_status IN (200, 409)),
    response_json TEXT NOT NULL,
    PRIMARY KEY (device_id, request_id)
) STRICT;