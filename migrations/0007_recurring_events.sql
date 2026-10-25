-- Series and independently addressed exception records form one versioned aggregate.
CREATE TABLE calendar_series (
    id TEXT PRIMARY KEY NOT NULL,
    version INTEGER NOT NULL CHECK(version>0),
    deleted INTEGER NOT NULL CHECK(deleted IN (0,1)),
    data TEXT,
    CHECK((deleted=0 AND data IS NOT NULL AND json_valid(data) AND json_type(data)='object')
        OR (deleted=1 AND data IS NULL))
) STRICT;
CREATE INDEX calendar_series_live ON calendar_series(id COLLATE BINARY) WHERE deleted=0;
CREATE TABLE sync_changes_v7 (
    sequence INTEGER PRIMARY KEY AUTOINCREMENT,
    record_id TEXT REFERENCES sync_records(id),
    version INTEGER NOT NULL CHECK(version>0),
    deleted INTEGER NOT NULL CHECK(deleted IN (0,1)),
    content TEXT,
    device_id TEXT NOT NULL REFERENCES devices(id),
    entity_type TEXT NOT NULL DEFAULT 'record' CHECK(entity_type IN ('record','todo','event','series')),
    todo_id TEXT REFERENCES todos(id),
    title TEXT,
    completed INTEGER,
    event_id TEXT REFERENCES events(id),
    event_data TEXT,
    series_id TEXT REFERENCES calendar_series(id),
    series_data TEXT,
    UNIQUE(record_id,version), UNIQUE(todo_id,version), UNIQUE(event_id,version), UNIQUE(series_id,version),
    CHECK((entity_type='record' AND record_id IS NOT NULL AND todo_id IS NULL AND event_id IS NULL AND series_id IS NULL
        AND title IS NULL AND completed IS NULL AND event_data IS NULL AND series_data IS NULL
        AND ((deleted=0 AND content IS NOT NULL) OR (deleted=1 AND content IS NULL)))
    OR (entity_type='todo' AND todo_id IS NOT NULL AND record_id IS NULL AND event_id IS NULL AND series_id IS NULL
        AND content IS NULL AND event_data IS NULL AND series_data IS NULL
        AND ((deleted=0 AND title IS NOT NULL AND completed IS NOT NULL AND completed IN (0,1)
            AND length(CAST(title AS BLOB)) BETWEEN 1 AND 1024 AND instr(title,char(0))=0)
            OR (deleted=1 AND title IS NULL AND completed IS NULL)))
    OR (entity_type='event' AND event_id IS NOT NULL AND record_id IS NULL AND todo_id IS NULL AND series_id IS NULL
        AND content IS NULL AND title IS NULL AND completed IS NULL AND series_data IS NULL
        AND ((deleted=0 AND event_data IS NOT NULL AND json_valid(event_data) AND json_type(event_data)='object')
            OR (deleted=1 AND event_data IS NULL)))
    OR (entity_type='series' AND series_id IS NOT NULL AND record_id IS NULL AND todo_id IS NULL AND event_id IS NULL
        AND content IS NULL AND title IS NULL AND completed IS NULL AND event_data IS NULL
        AND ((deleted=0 AND series_data IS NOT NULL AND json_valid(series_data) AND json_type(series_data)='object')
            OR (deleted=1 AND series_data IS NULL))))
) STRICT;
INSERT INTO sync_changes_v7(sequence,record_id,version,deleted,content,device_id,entity_type,todo_id,title,completed,event_id,event_data)
    SELECT sequence,record_id,version,deleted,content,device_id,entity_type,todo_id,title,completed,event_id,event_data FROM sync_changes ORDER BY sequence;
DROP TABLE sync_changes;
ALTER TABLE sync_changes_v7 RENAME TO sync_changes;
CREATE TABLE series_requests (
    device_id TEXT NOT NULL REFERENCES devices(id),
    request_id TEXT NOT NULL,
    request_json TEXT NOT NULL,
    response_status INTEGER NOT NULL CHECK(response_status IN (200,409)),
    response_json TEXT NOT NULL,
    PRIMARY KEY(device_id,request_id)
) STRICT;
