-- Finite project authority and relations owned by each todo; old history is copied verbatim.
CREATE TABLE time_projects(
 id TEXT PRIMARY KEY NOT NULL,version INTEGER NOT NULL CHECK(version>0),
 deleted INTEGER NOT NULL CHECK(deleted IN(0,1)),data TEXT,
 CHECK((deleted=0 AND data IS NOT NULL AND json_valid(data) AND json_type(data)='object') OR (deleted=1 AND data IS NULL))
) STRICT;
CREATE INDEX time_project_parent ON time_projects(json_extract(data,'$.parent_id')) WHERE deleted=0;
CREATE TABLE project_requests(
 device_id TEXT NOT NULL REFERENCES devices(id),request_id TEXT NOT NULL,request_json TEXT NOT NULL,
 response_status INTEGER NOT NULL CHECK(response_status IN(200,409)),response_json TEXT NOT NULL,
 reference_sequence INTEGER NOT NULL CHECK(reference_sequence>=0),
 PRIMARY KEY(device_id,request_id)
) STRICT;
ALTER TABLE todos ADD COLUMN relations TEXT CHECK(relations IS NULL OR(deleted=0 AND json_valid(relations) AND json_type(relations)='object'));
ALTER TABLE todo_requests ADD COLUMN reference_sequence INTEGER CHECK(reference_sequence>=0);
CREATE INDEX todo_parent ON todos(json_extract(relations,'$.parent_id')) WHERE deleted=0;
CREATE INDEX todo_primary_project ON todos(json_extract(relations,'$.primary_project_id')) WHERE deleted=0;
CREATE TABLE sync_changes_v15(
 sequence INTEGER PRIMARY KEY AUTOINCREMENT,record_id TEXT REFERENCES sync_records(id),
 version INTEGER NOT NULL CHECK(version>0),deleted INTEGER NOT NULL CHECK(deleted IN(0,1)),
 content TEXT,device_id TEXT NOT NULL REFERENCES devices(id),
 entity_type TEXT NOT NULL DEFAULT 'record' CHECK(entity_type IN('record','todo','event','series','finance','project')),
 todo_id TEXT REFERENCES todos(id),title TEXT,completed INTEGER,event_id TEXT REFERENCES events(id),event_data TEXT,
 series_id TEXT REFERENCES calendar_series(id),series_data TEXT,
 deadline TEXT CHECK(deadline IS NULL OR(entity_type='todo' AND deleted=0 AND json_valid(deadline) AND json_type(deadline)='object')),
 plan TEXT CHECK(plan IS NULL OR(entity_type='todo' AND deleted=0 AND json_valid(plan) AND json_type(plan)='object')),
 finance_id TEXT REFERENCES finance_entries(id),finance_data TEXT,
 project_id TEXT REFERENCES time_projects(id),project_data TEXT,
 relations TEXT CHECK(relations IS NULL OR(entity_type='todo' AND deleted=0 AND json_valid(relations) AND json_type(relations)='object')),
 UNIQUE(record_id,version),UNIQUE(todo_id,version),UNIQUE(event_id,version),UNIQUE(series_id,version),UNIQUE(finance_id,version),UNIQUE(project_id,version),
 CHECK(
 (entity_type='record' AND record_id IS NOT NULL AND todo_id IS NULL AND event_id IS NULL AND series_id IS NULL
 AND title IS NULL AND completed IS NULL AND event_data IS NULL AND series_data IS NULL
 AND((deleted=0 AND content IS NOT NULL)OR(deleted=1 AND content IS NULL)))
 OR(entity_type='todo' AND todo_id IS NOT NULL AND record_id IS NULL AND event_id IS NULL AND series_id IS NULL
 AND content IS NULL AND event_data IS NULL AND series_data IS NULL
 AND((deleted=0 AND title IS NOT NULL AND completed IS NOT NULL AND completed IN(0,1) AND length(CAST(title AS BLOB)) BETWEEN 1 AND 1024 AND instr(title,char(0))=0)OR(deleted=1 AND title IS NULL AND completed IS NULL)))
 OR(entity_type='event' AND event_id IS NOT NULL AND record_id IS NULL AND todo_id IS NULL AND series_id IS NULL
 AND content IS NULL AND title IS NULL AND completed IS NULL AND series_data IS NULL
 AND((deleted=0 AND event_data IS NOT NULL AND json_valid(event_data) AND json_type(event_data)='object')OR(deleted=1 AND event_data IS NULL)))
 OR(entity_type='series' AND series_id IS NOT NULL AND record_id IS NULL AND todo_id IS NULL AND event_id IS NULL
 AND content IS NULL AND title IS NULL AND completed IS NULL AND event_data IS NULL
 AND((deleted=0 AND series_data IS NOT NULL AND json_valid(series_data) AND json_type(series_data)='object')OR(deleted=1 AND series_data IS NULL)))
 OR(entity_type='finance' AND finance_id IS NOT NULL AND record_id IS NULL AND todo_id IS NULL AND event_id IS NULL AND series_id IS NULL
 AND content IS NULL AND title IS NULL AND completed IS NULL AND event_data IS NULL AND series_data IS NULL
 AND finance_data IS NOT NULL AND json_valid(finance_data) AND json_type(finance_data)='object')
 OR(entity_type='project' AND project_id IS NOT NULL AND record_id IS NULL AND todo_id IS NULL AND event_id IS NULL AND series_id IS NULL
 AND content IS NULL AND title IS NULL AND completed IS NULL AND event_data IS NULL AND series_data IS NULL
 AND((deleted=0 AND project_data IS NOT NULL AND json_valid(project_data) AND json_type(project_data)='object')OR(deleted=1 AND project_data IS NULL)))),
 CHECK((entity_type='project' AND project_id IS NOT NULL)OR(entity_type!='project' AND project_id IS NULL AND project_data IS NULL)),
 CHECK((entity_type='finance' AND finance_id IS NOT NULL AND finance_data IS NOT NULL)OR(entity_type!='finance' AND finance_id IS NULL AND finance_data IS NULL))
) STRICT;
INSERT INTO sync_changes_v15(sequence,record_id,version,deleted,content,device_id,entity_type,todo_id,title,completed,event_id,event_data,series_id,series_data,deadline,plan,finance_id,finance_data)
 SELECT sequence,record_id,version,deleted,content,device_id,entity_type,todo_id,title,completed,event_id,event_data,series_id,series_data,deadline,plan,finance_id,finance_data FROM sync_changes ORDER BY sequence;
DROP TABLE sync_changes;
ALTER TABLE sync_changes_v15 RENAME TO sync_changes;
CREATE TABLE sync_conflicts_v15 (
    id TEXT PRIMARY KEY NOT NULL CHECK(length(id)=64),
    client_id TEXT NOT NULL REFERENCES devices(id),
    entity_type TEXT NOT NULL CHECK(entity_type IN('record','todo','event','series','finance','project')),
    entity_id TEXT NOT NULL,
    request_id TEXT NOT NULL,
    generation TEXT NOT NULL CHECK(length(generation)=64),
    base_version INTEGER NOT NULL CHECK(base_version>=0),
    base_json TEXT NOT NULL CHECK(json_valid(base_json)),
    request_json TEXT NOT NULL CHECK(json_valid(request_json)),
    local_json TEXT NOT NULL CHECK(json_valid(local_json)),
    remote_json TEXT NOT NULL CHECK(json_valid(remote_json)),
    reason TEXT NOT NULL,
    resolved INTEGER NOT NULL DEFAULT 0 CHECK(resolved IN(0,1)),
    UNIQUE(client_id,entity_type,request_id)
) STRICT;

CREATE TABLE sync_decisions_v15 (
    id TEXT NOT NULL,
    conflict_id TEXT NOT NULL REFERENCES sync_conflicts_v15(id),
    client_id TEXT NOT NULL REFERENCES devices(id),
    generation TEXT NOT NULL CHECK(length(generation)=64),
    decision_json TEXT NOT NULL CHECK(json_valid(decision_json)),
    result_status INTEGER CHECK(result_status IN(200,409)),
    result_json TEXT CHECK(result_json IS NULL OR json_valid(result_json)),
    PRIMARY KEY(client_id,id),
    CHECK((result_status IS NULL)=(result_json IS NULL))
) STRICT;
INSERT INTO sync_conflicts_v15 SELECT * FROM sync_conflicts;
INSERT INTO sync_decisions_v15 SELECT * FROM sync_decisions;
DROP TABLE sync_decisions;
DROP TABLE sync_conflicts;
ALTER TABLE sync_conflicts_v15 RENAME TO sync_conflicts;
ALTER TABLE sync_decisions_v15 RENAME TO sync_decisions;
CREATE INDEX sync_conflicts_entity ON sync_conflicts(entity_type,entity_id);
