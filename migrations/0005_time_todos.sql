-- Authoritative current todo state. Deleted IDs remain reserved permanently.
CREATE TABLE todos (
    id TEXT PRIMARY KEY NOT NULL,
    version INTEGER NOT NULL CHECK (version > 0),
    deleted INTEGER NOT NULL CHECK (deleted IN (0, 1)),
    title TEXT,
    completed INTEGER,
    CHECK ((deleted = 0 AND title IS NOT NULL AND completed IS NOT NULL AND completed IN (0, 1)
            AND length(CAST(title AS BLOB)) BETWEEN 1 AND 1024 AND instr(title, char(0)) = 0)
        OR (deleted = 1 AND title IS NULL AND completed IS NULL))
) STRICT;

-- Keep the existing global sequence and every old record snapshot verbatim.
CREATE TABLE sync_changes_v5 (
    sequence INTEGER PRIMARY KEY AUTOINCREMENT,
    record_id TEXT REFERENCES sync_records(id),
    version INTEGER NOT NULL CHECK (version > 0),
    deleted INTEGER NOT NULL CHECK (deleted IN (0, 1)),
    content TEXT,
    device_id TEXT NOT NULL REFERENCES devices(id),
    entity_type TEXT NOT NULL DEFAULT 'record' CHECK (entity_type IN ('record', 'todo')),
    todo_id TEXT REFERENCES todos(id),
    title TEXT,
    completed INTEGER,
    UNIQUE (record_id, version),
    UNIQUE (todo_id, version),
    CHECK ((entity_type = 'record' AND record_id IS NOT NULL AND todo_id IS NULL AND title IS NULL AND completed IS NULL
            AND ((deleted = 0 AND content IS NOT NULL) OR (deleted = 1 AND content IS NULL)))
        OR (entity_type = 'todo' AND todo_id IS NOT NULL AND record_id IS NULL AND content IS NULL
            AND ((deleted = 0 AND title IS NOT NULL AND completed IS NOT NULL AND completed IN (0, 1)
                    AND length(CAST(title AS BLOB)) BETWEEN 1 AND 1024 AND instr(title, char(0)) = 0)
                OR (deleted = 1 AND title IS NULL AND completed IS NULL))))
) STRICT;
INSERT INTO sync_changes_v5 (sequence, record_id, version, deleted, content, device_id)
    SELECT sequence, record_id, version, deleted, content, device_id FROM sync_changes ORDER BY sequence;
DROP TABLE sync_changes;
ALTER TABLE sync_changes_v5 RENAME TO sync_changes;

-- One todo namespace across all mutation methods/paths, separate from legacy records.
CREATE TABLE todo_requests (
    device_id TEXT NOT NULL REFERENCES devices(id),
    request_id TEXT NOT NULL,
    request_json TEXT NOT NULL,
    response_status INTEGER NOT NULL CHECK (response_status IN (200, 409)),
    response_json TEXT NOT NULL,
    PRIMARY KEY (device_id, request_id)
) STRICT;
