-- Mail-local authoritative objects, source maps, immutable content, and execution receipts.
CREATE TABLE mail_objects(id TEXT PRIMARY KEY NOT NULL,kind TEXT NOT NULL CHECK(kind IN('account','folder','message','draft','operation')),version INTEGER NOT NULL CHECK(version>0),deleted INTEGER NOT NULL CHECK(deleted IN(0,1)),data TEXT,CHECK((deleted=0 AND data IS NOT NULL AND json_valid(data) AND json_type(data)='object') OR (deleted=1 AND data IS NULL))) STRICT;
CREATE TABLE mail_requests(device_id TEXT NOT NULL REFERENCES devices(id),request_id TEXT NOT NULL,request_json TEXT NOT NULL,response_status INTEGER NOT NULL CHECK(response_status IN(200,409)),response_json TEXT NOT NULL,reference_sequence INTEGER NOT NULL CHECK(reference_sequence>=0),PRIMARY KEY(device_id,request_id)) STRICT;
CREATE TABLE mail_blobs(hash TEXT PRIMARY KEY NOT NULL CHECK(length(hash)=64),byte_length INTEGER NOT NULL CHECK(byte_length BETWEEN 0 AND 33554432),bytes BLOB NOT NULL,CHECK(length(bytes)=byte_length)) STRICT;
CREATE TABLE mail_remote_ids(account_id TEXT NOT NULL REFERENCES mail_objects(id),kind TEXT NOT NULL CHECK(kind IN('folder','message')),remote_id TEXT NOT NULL CHECK(length(remote_id) BETWEEN 1 AND 4096),object_id TEXT NOT NULL UNIQUE REFERENCES mail_objects(id),PRIMARY KEY(account_id,kind,remote_id)) STRICT;
CREATE TABLE mail_cursors(account_id TEXT NOT NULL REFERENCES mail_objects(id),scope TEXT NOT NULL,cursor_json TEXT NOT NULL CHECK(json_valid(cursor_json)),PRIMARY KEY(account_id,scope)) STRICT;
CREATE TABLE mail_send_claims(draft_id TEXT NOT NULL REFERENCES mail_objects(id),draft_version INTEGER NOT NULL CHECK(draft_version>0),attempt_key TEXT NOT NULL,operation_id TEXT NOT NULL UNIQUE REFERENCES mail_objects(id),PRIMARY KEY(draft_id,draft_version,attempt_key)) STRICT;
CREATE TABLE mail_effect_receipts(id TEXT PRIMARY KEY NOT NULL,account_id TEXT NOT NULL REFERENCES mail_objects(id),operation_id TEXT REFERENCES mail_objects(id),actor_device_id TEXT NOT NULL REFERENCES devices(id),reference_sequence INTEGER NOT NULL CHECK(reference_sequence>=0),observation_json TEXT NOT NULL CHECK(json_valid(observation_json)),response_json TEXT NOT NULL CHECK(json_valid(response_json))) STRICT;
CREATE TABLE mail_message_search(object_id TEXT PRIMARY KEY NOT NULL REFERENCES mail_objects(id),text TEXT NOT NULL) STRICT;
-- Provider-specific encrypted credentials and one-use OAuth state DDL is supplied separately.

CREATE TABLE mail_credentials(account_id TEXT PRIMARY KEY NOT NULL REFERENCES mail_objects(id),revision INTEGER NOT NULL CHECK(revision>0),encrypted_json TEXT NOT NULL CHECK(json_valid(encrypted_json))) STRICT;
CREATE TABLE mail_authorizations(state_hash TEXT PRIMARY KEY NOT NULL CHECK(length(state_hash)=64),account_id TEXT NOT NULL REFERENCES mail_objects(id),account_version INTEGER NOT NULL CHECK(account_version>0),provider TEXT NOT NULL CHECK(provider IN('graph','cloud_mail')),owner_session_hash BLOB NOT NULL CHECK(length(owner_session_hash)=32),client_id TEXT NOT NULL REFERENCES devices(id),generation TEXT NOT NULL CHECK(length(generation)=64),private_json TEXT NOT NULL CHECK(json_valid(private_json)),expires_at INTEGER NOT NULL,consumed INTEGER NOT NULL DEFAULT 0 CHECK(consumed IN(0,1))) STRICT;

CREATE TABLE mail_draft_links(draft_id TEXT PRIMARY KEY NOT NULL REFERENCES mail_objects(id),account_id TEXT NOT NULL REFERENCES mail_objects(id),remote_id TEXT NOT NULL,draft_version INTEGER NOT NULL CHECK(draft_version>0),remote_revision TEXT,UNIQUE(account_id,remote_id)) STRICT;
CREATE TABLE sync_changes_v19(
 sequence INTEGER PRIMARY KEY AUTOINCREMENT,record_id TEXT REFERENCES sync_records(id),
 version INTEGER NOT NULL CHECK(version>0),deleted INTEGER NOT NULL CHECK(deleted IN(0,1)),
 content TEXT,device_id TEXT NOT NULL REFERENCES devices(id),
 entity_type TEXT NOT NULL DEFAULT 'record' CHECK(entity_type IN('record','todo','event','series','finance','project','todo_series','vault','mail')),
 todo_id TEXT REFERENCES todos(id),title TEXT,completed INTEGER,event_id TEXT REFERENCES events(id),event_data TEXT,
 series_id TEXT REFERENCES calendar_series(id),series_data TEXT,
 deadline TEXT CHECK(deadline IS NULL OR(entity_type='todo' AND deleted=0 AND json_valid(deadline) AND json_type(deadline)='object')),
 plan TEXT CHECK(plan IS NULL OR(entity_type='todo' AND deleted=0 AND json_valid(plan) AND json_type(plan)='object')),
 finance_id TEXT REFERENCES finance_entries(id),finance_data TEXT,
 project_id TEXT REFERENCES time_projects(id),project_data TEXT,
 relations TEXT CHECK(relations IS NULL OR(entity_type='todo' AND deleted=0 AND json_valid(relations) AND json_type(relations)='object')),
 todo_extra_plans TEXT CHECK(todo_extra_plans IS NULL OR(entity_type='todo' AND deleted=0 AND plan IS NOT NULL AND json_valid(todo_extra_plans) AND json_type(todo_extra_plans)='array' AND json_array_length(todo_extra_plans) BETWEEN 1 AND 31)),
 todo_completed_at TEXT CHECK(todo_completed_at IS NULL OR(entity_type='todo' AND deleted=0 AND completed=1 AND length(todo_completed_at)=30)),
 todo_source TEXT CHECK(todo_source IS NULL OR(entity_type='todo' AND json_valid(todo_source) AND json_type(todo_source)='object')),
 todo_skipped INTEGER CHECK(todo_skipped IS NULL OR(entity_type='todo' AND deleted=0 AND completed=0 AND todo_source IS NOT NULL AND todo_skipped=1)),
 todo_series_id TEXT REFERENCES todo_series(id),todo_series_data TEXT,
 vault_id TEXT REFERENCES vault_objects(id),vault_data TEXT,
 mail_id TEXT REFERENCES mail_objects(id),mail_data TEXT,
 UNIQUE(mail_id,version),
 UNIQUE(vault_id,version),
 UNIQUE(todo_series_id,version),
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
 OR(entity_type='todo_series' AND todo_series_id IS NOT NULL AND record_id IS NULL AND todo_id IS NULL AND event_id IS NULL AND series_id IS NULL AND content IS NULL AND title IS NULL AND completed IS NULL AND event_data IS NULL AND series_data IS NULL AND ((deleted=0 AND todo_series_data IS NOT NULL AND json_valid(todo_series_data) AND json_type(todo_series_data)='object')OR(deleted=1 AND todo_series_data IS NULL)))
 OR(entity_type='mail' AND mail_id IS NOT NULL AND mail_data IS NOT NULL AND json_valid(mail_data) AND json_type(mail_data)='object' AND record_id IS NULL AND todo_id IS NULL AND event_id IS NULL AND series_id IS NULL AND content IS NULL AND title IS NULL AND completed IS NULL AND event_data IS NULL AND series_data IS NULL)
 OR(entity_type='vault' AND vault_id IS NOT NULL AND vault_data IS NOT NULL AND json_valid(vault_data) AND json_type(vault_data)='object' AND record_id IS NULL AND todo_id IS NULL AND event_id IS NULL AND series_id IS NULL AND content IS NULL AND title IS NULL AND completed IS NULL AND event_data IS NULL AND series_data IS NULL)
 OR(entity_type='project' AND project_id IS NOT NULL AND record_id IS NULL AND todo_id IS NULL AND event_id IS NULL AND series_id IS NULL
 AND content IS NULL AND title IS NULL AND completed IS NULL AND event_data IS NULL AND series_data IS NULL
 AND((deleted=0 AND project_data IS NOT NULL AND json_valid(project_data) AND json_type(project_data)='object')OR(deleted=1 AND project_data IS NULL)))),
 CHECK((entity_type='mail' AND mail_id IS NOT NULL AND mail_data IS NOT NULL)OR(entity_type!='mail' AND mail_id IS NULL AND mail_data IS NULL)),
 CHECK((entity_type='vault' AND vault_id IS NOT NULL AND vault_data IS NOT NULL)OR(entity_type!='vault' AND vault_id IS NULL AND vault_data IS NULL)),
 CHECK((entity_type='todo_series' AND todo_series_id IS NOT NULL)OR(entity_type!='todo_series' AND todo_series_id IS NULL AND todo_series_data IS NULL)),
 CHECK((entity_type='project' AND project_id IS NOT NULL)OR(entity_type!='project' AND project_id IS NULL AND project_data IS NULL)),
 CHECK((entity_type='finance' AND finance_id IS NOT NULL AND finance_data IS NOT NULL)OR(entity_type!='finance' AND finance_id IS NULL AND finance_data IS NULL))
) STRICT;
INSERT INTO sync_changes_v19(sequence,record_id,version,deleted,content,device_id,entity_type,todo_id,title,completed,event_id,event_data,series_id,series_data,deadline,plan,finance_id,finance_data,project_id,project_data,relations,todo_extra_plans,todo_completed_at,todo_source,todo_skipped,todo_series_id,todo_series_data,vault_id,vault_data) SELECT sequence,record_id,version,deleted,content,device_id,entity_type,todo_id,title,completed,event_id,event_data,series_id,series_data,deadline,plan,finance_id,finance_data,project_id,project_data,relations,todo_extra_plans,todo_completed_at,todo_source,todo_skipped,todo_series_id,todo_series_data,vault_id,vault_data FROM sync_changes ORDER BY sequence;
DROP TABLE sync_changes;
ALTER TABLE sync_changes_v19 RENAME TO sync_changes;
CREATE TABLE sync_conflicts_v19 (
    id TEXT PRIMARY KEY NOT NULL CHECK(length(id)=64),
    client_id TEXT NOT NULL REFERENCES devices(id),
    entity_type TEXT NOT NULL CHECK(entity_type IN('record','todo','event','series','finance','project','todo_series','vault','mail')),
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

CREATE TABLE sync_decisions_v19 (
    id TEXT NOT NULL,
    conflict_id TEXT NOT NULL REFERENCES sync_conflicts_v19(id),
    client_id TEXT NOT NULL REFERENCES devices(id),
    generation TEXT NOT NULL CHECK(length(generation)=64),
    decision_json TEXT NOT NULL CHECK(json_valid(decision_json)),
    result_status INTEGER CHECK(result_status IN(200,409)),
    result_json TEXT CHECK(result_json IS NULL OR json_valid(result_json)),
    PRIMARY KEY(client_id,id),
    CHECK((result_status IS NULL)=(result_json IS NULL))
) STRICT;
INSERT INTO sync_conflicts_v19 SELECT * FROM sync_conflicts;
INSERT INTO sync_decisions_v19 SELECT * FROM sync_decisions;
DROP TABLE sync_decisions;
DROP TABLE sync_conflicts;
ALTER TABLE sync_conflicts_v19 RENAME TO sync_conflicts;
ALTER TABLE sync_decisions_v19 RENAME TO sync_decisions;
CREATE INDEX sync_conflicts_entity ON sync_conflicts(entity_type,entity_id);
