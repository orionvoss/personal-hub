-- events is the authoritative calendar model; data is validated EventData JSON.
CREATE TABLE events (
    id TEXT PRIMARY KEY NOT NULL,
    version INTEGER NOT NULL CHECK (version > 0),
    deleted INTEGER NOT NULL CHECK (deleted IN (0,1)),
    data TEXT,
    CHECK ((deleted=0 AND data IS NOT NULL AND json_valid(data) AND json_type(data)='object')
        OR (deleted=1 AND data IS NULL))
) STRICT;
CREATE INDEX events_timed_range ON events(json_extract(data,'$.time.start_at'),json_extract(data,'$.time.end_at')) WHERE deleted=0;
CREATE INDEX events_date_range ON events(json_extract(data,'$.time.start_date'),json_extract(data,'$.time.end_date')) WHERE deleted=0;
-- Keep every existing sequence and record/todo snapshot verbatim.
CREATE TABLE sync_changes_v6 (
    sequence INTEGER PRIMARY KEY AUTOINCREMENT,
    record_id TEXT REFERENCES sync_records(id),
    version INTEGER NOT NULL CHECK (version > 0),
    deleted INTEGER NOT NULL CHECK (deleted IN (0,1)),
    content TEXT,
    device_id TEXT NOT NULL REFERENCES devices(id),
    entity_type TEXT NOT NULL DEFAULT 'record' CHECK (entity_type IN ('record','todo','event')),
    todo_id TEXT REFERENCES todos(id),
    title TEXT,
    completed INTEGER,
    event_id TEXT REFERENCES events(id),
    event_data TEXT,
    UNIQUE(record_id,version), UNIQUE(todo_id,version), UNIQUE(event_id,version),
    CHECK ((entity_type='record' AND record_id IS NOT NULL AND todo_id IS NULL AND event_id IS NULL
            AND title IS NULL AND completed IS NULL AND event_data IS NULL
            AND ((deleted=0 AND content IS NOT NULL) OR (deleted=1 AND content IS NULL)))
        OR (entity_type='todo' AND todo_id IS NOT NULL AND record_id IS NULL AND event_id IS NULL
            AND content IS NULL AND event_data IS NULL
            AND ((deleted=0 AND title IS NOT NULL AND completed IS NOT NULL AND completed IN (0,1)
                AND length(CAST(title AS BLOB)) BETWEEN 1 AND 1024 AND instr(title,char(0))=0)
                OR (deleted=1 AND title IS NULL AND completed IS NULL)))
        OR (entity_type='event' AND event_id IS NOT NULL AND record_id IS NULL AND todo_id IS NULL
            AND content IS NULL AND title IS NULL AND completed IS NULL
            AND ((deleted=0 AND event_data IS NOT NULL AND json_valid(event_data) AND json_type(event_data)='object')
                OR (deleted=1 AND event_data IS NULL))))
) STRICT;
INSERT INTO sync_changes_v6(sequence,record_id,version,deleted,content,device_id,entity_type,todo_id,title,completed)
    SELECT sequence,record_id,version,deleted,content,device_id,entity_type,todo_id,title,completed FROM sync_changes ORDER BY sequence;
DROP TABLE sync_changes;
ALTER TABLE sync_changes_v6 RENAME TO sync_changes;
CREATE TABLE event_requests (
    device_id TEXT NOT NULL REFERENCES devices(id),
    request_id TEXT NOT NULL,
    request_json TEXT NOT NULL,
    response_status INTEGER NOT NULL CHECK (response_status IN (200,409)),
    response_json TEXT NOT NULL,
    PRIMARY KEY(device_id,request_id)
) STRICT;
