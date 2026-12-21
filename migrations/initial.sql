CREATE TABLE _storage_probe (
    id INTEGER PRIMARY KEY,
    value TEXT NOT NULL
, revision INTEGER NOT NULL DEFAULT 1 CHECK (revision > 0)) STRICT;

CREATE TABLE receipt_namespaces (
    id TEXT PRIMARY KEY NOT NULL CHECK(length(id) BETWEEN 1 AND 64 AND id NOT GLOB '*[^A-Za-z0-9_-]*')
) STRICT;

CREATE TABLE sync_records (
    id TEXT PRIMARY KEY NOT NULL,
    version INTEGER NOT NULL CHECK (version > 0),
    deleted INTEGER NOT NULL CHECK (deleted IN (0, 1)),
    content TEXT,
    CHECK ((deleted = 0 AND content IS NOT NULL) OR (deleted = 1 AND content IS NULL))
) STRICT;

CREATE TABLE sync_requests (
    device_id TEXT NOT NULL REFERENCES receipt_namespaces(id),
    request_id TEXT NOT NULL,
    request_json TEXT NOT NULL,
    response_status INTEGER NOT NULL CHECK (response_status IN (200, 409)),
    response_json TEXT NOT NULL,
    PRIMARY KEY (device_id, request_id)
) STRICT;

CREATE TABLE sync_history (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    generation TEXT NOT NULL CHECK (length(generation) = 64 AND generation NOT GLOB '*[^0-9a-f]*'),
    restored_from_generation TEXT,
    restored_from_backup TEXT,
    restored_at_utc TEXT,
    baseline_sequence INTEGER NOT NULL DEFAULT 0 CHECK (baseline_sequence >= 0),
    CHECK ((restored_from_generation IS NULL AND restored_from_backup IS NULL AND restored_at_utc IS NULL AND baseline_sequence = 0)
        OR (restored_from_generation IS NOT NULL AND length(restored_from_generation) = 64
            AND restored_from_backup IS NOT NULL AND length(restored_from_backup) = 64 AND restored_at_utc IS NOT NULL))
) STRICT;

CREATE TABLE todos (
    id TEXT PRIMARY KEY NOT NULL,
    version INTEGER NOT NULL CHECK (version > 0),
    deleted INTEGER NOT NULL CHECK (deleted IN (0, 1)),
    title TEXT,
    completed INTEGER, deadline TEXT
    CHECK(deadline IS NULL OR (deleted=0 AND json_valid(deadline) AND json_type(deadline)='object')), plan TEXT
    CHECK(plan IS NULL OR (deleted=0 AND json_valid(plan) AND json_type(plan)='object')), relations TEXT CHECK(relations IS NULL OR(deleted=0 AND json_valid(relations) AND json_type(relations)='object')), extra_plans TEXT CHECK(extra_plans IS NULL OR
 (deleted=0 AND plan IS NOT NULL AND json_valid(extra_plans) AND json_type(extra_plans)='array' AND json_array_length(extra_plans) BETWEEN 1 AND 31)), completed_at TEXT CHECK(completed_at IS NULL OR
 (deleted=0 AND completed=1 AND length(completed_at)=30)), source TEXT CHECK(source IS NULL OR(json_valid(source) AND json_type(source)='object')), skipped INTEGER CHECK(skipped IS NULL OR(deleted=0 AND completed=0 AND source IS NOT NULL AND skipped=1)),
    CHECK ((deleted = 0 AND title IS NOT NULL AND completed IS NOT NULL AND completed IN (0, 1)
            AND length(CAST(title AS BLOB)) BETWEEN 1 AND 1024 AND instr(title, char(0)) = 0)
        OR (deleted = 1 AND title IS NULL AND completed IS NULL))
) STRICT;

CREATE TABLE todo_requests (
    device_id TEXT NOT NULL REFERENCES receipt_namespaces(id),
    request_id TEXT NOT NULL,
    request_json TEXT NOT NULL,
    response_status INTEGER NOT NULL CHECK (response_status IN (200, 409)),
    response_json TEXT NOT NULL, reference_sequence INTEGER CHECK(reference_sequence>=0),
    PRIMARY KEY (device_id, request_id)
) STRICT;

CREATE TABLE events (
    id TEXT PRIMARY KEY NOT NULL,
    version INTEGER NOT NULL CHECK (version > 0),
    deleted INTEGER NOT NULL CHECK (deleted IN (0,1)),
    data TEXT,
    CHECK ((deleted=0 AND data IS NOT NULL AND json_valid(data) AND json_type(data)='object')
        OR (deleted=1 AND data IS NULL))
) STRICT;

CREATE TABLE event_requests (
    device_id TEXT NOT NULL REFERENCES receipt_namespaces(id),
    request_id TEXT NOT NULL,
    request_json TEXT NOT NULL,
    response_status INTEGER NOT NULL CHECK (response_status IN (200,409)),
    response_json TEXT NOT NULL,
    PRIMARY KEY(device_id,request_id)
) STRICT;

CREATE TABLE calendar_series (
    id TEXT PRIMARY KEY NOT NULL,
    version INTEGER NOT NULL CHECK(version>0),
    deleted INTEGER NOT NULL CHECK(deleted IN (0,1)),
    data TEXT,
    CHECK((deleted=0 AND data IS NOT NULL AND json_valid(data) AND json_type(data)='object')
        OR (deleted=1 AND data IS NULL))
) STRICT;

CREATE TABLE series_requests (
    device_id TEXT NOT NULL REFERENCES receipt_namespaces(id),
    request_id TEXT NOT NULL,
    request_json TEXT NOT NULL,
    response_status INTEGER NOT NULL CHECK(response_status IN (200,409)),
    response_json TEXT NOT NULL,
    PRIMARY KEY(device_id,request_id)
) STRICT;

CREATE TABLE finance_requests(
 device_id TEXT NOT NULL REFERENCES receipt_namespaces(id),request_id TEXT NOT NULL,request_json TEXT NOT NULL,
 response_status INTEGER NOT NULL CHECK(response_status IN(200,409)),response_json TEXT NOT NULL,
 reference_sequence INTEGER NOT NULL CHECK(reference_sequence>=0),as_of TEXT NOT NULL, time_zone TEXT NOT NULL DEFAULT 'Asia/Hong_Kong',
 PRIMARY KEY(device_id,request_id)
) STRICT;

CREATE TABLE "finance_entries"(
 id TEXT PRIMARY KEY NOT NULL,
 kind TEXT NOT NULL CHECK(kind IN ('account','transaction','budget','bill_plan','bill_period')),
 version INTEGER NOT NULL CHECK(version>0),deleted INTEGER NOT NULL CHECK(deleted IN(0,1)),
 data TEXT,created_at TEXT NOT NULL,updated_at TEXT NOT NULL,
 CHECK((deleted=0 AND data IS NOT NULL AND json_valid(data) AND json_type(data)='object') OR (deleted=1 AND data IS NULL))
) STRICT;

CREATE TABLE "finance_endpoints"(
 id TEXT PRIMARY KEY NOT NULL,account_id TEXT NOT NULL REFERENCES "finance_entries"(id),currency TEXT NOT NULL
) STRICT;

CREATE TABLE "finance_postings"(
 transaction_id TEXT NOT NULL REFERENCES "finance_entries"(id),endpoint_id TEXT NOT NULL REFERENCES "finance_endpoints"(id),
 date TEXT NOT NULL,delta INTEGER NOT NULL CHECK(delta!=0),
 PRIMARY KEY(transaction_id,endpoint_id)
) STRICT;

CREATE TABLE owner_login_limit (
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    window_start INTEGER NOT NULL CHECK(window_start>=0),
    attempts INTEGER NOT NULL CHECK(attempts>=0)
) STRICT;

CREATE TABLE owner_sessions (
    session_id TEXT NOT NULL UNIQUE DEFAULT (lower(hex(randomblob(16)))) CHECK(length(session_id)=32),
    sync_scope TEXT NOT NULL DEFAULT 'all' CHECK (sync_scope IN ('all','time','finance','material','mail','vault')),
    token_hash BLOB PRIMARY KEY NOT NULL CHECK(length(token_hash)=32),
    client_id TEXT NOT NULL REFERENCES receipt_namespaces(id),
    epoch INTEGER NOT NULL CHECK(epoch>0),
    program INTEGER NOT NULL CHECK(program IN(0,1)),
    csrf TEXT NOT NULL CHECK(length(csrf)=64 AND csrf NOT GLOB '*[^0-9a-f]*'),
    created_at INTEGER NOT NULL CHECK(created_at>=0),
    last_seen INTEGER NOT NULL CHECK(last_seen>=created_at),
    expires_at INTEGER NOT NULL CHECK(expires_at>created_at),
    revoked INTEGER NOT NULL DEFAULT 0 CHECK(revoked IN(0,1))
, entry_id INTEGER) STRICT;

CREATE TABLE owner_access (
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    verifier BLOB NOT NULL CHECK(length(verifier)=32),
    epoch INTEGER NOT NULL CHECK(epoch>0)
) STRICT;

CREATE TABLE time_projects(
 id TEXT PRIMARY KEY NOT NULL,version INTEGER NOT NULL CHECK(version>0),
 deleted INTEGER NOT NULL CHECK(deleted IN(0,1)),data TEXT,
 CHECK((deleted=0 AND data IS NOT NULL AND json_valid(data) AND json_type(data)='object') OR (deleted=1 AND data IS NULL))
) STRICT;

CREATE TABLE project_requests(
 device_id TEXT NOT NULL REFERENCES receipt_namespaces(id),request_id TEXT NOT NULL,request_json TEXT NOT NULL,
 response_status INTEGER NOT NULL CHECK(response_status IN(200,409)),response_json TEXT NOT NULL,
 reference_sequence INTEGER NOT NULL CHECK(reference_sequence>=0),
 PRIMARY KEY(device_id,request_id)
) STRICT;

CREATE TABLE todo_series(id TEXT PRIMARY KEY NOT NULL,version INTEGER NOT NULL CHECK(version>0),deleted INTEGER NOT NULL CHECK(deleted IN(0,1)),data TEXT,
 CHECK((deleted=0 AND data IS NOT NULL AND json_valid(data) AND json_type(data)='object')OR(deleted=1 AND data IS NULL))) STRICT;

CREATE TABLE todo_series_requests(device_id TEXT NOT NULL REFERENCES receipt_namespaces(id),request_id TEXT NOT NULL,request_json TEXT NOT NULL,response_status INTEGER NOT NULL CHECK(response_status IN(200,409)),response_json TEXT NOT NULL,reference_sequence INTEGER NOT NULL CHECK(reference_sequence>=0),PRIMARY KEY(device_id,request_id)) STRICT;

CREATE TABLE vault_objects(
 id TEXT PRIMARY KEY NOT NULL,kind TEXT NOT NULL CHECK(kind IN('header','item')),
 version INTEGER NOT NULL CHECK(version>0),deleted INTEGER NOT NULL CHECK(deleted IN(0,1)),data TEXT,
 CHECK((kind='header' AND id='vault-header' AND deleted=0)OR(kind='item' AND id!='vault-header')),
 CHECK((deleted=0 AND data IS NOT NULL AND json_valid(data) AND json_type(data)='object')OR(deleted=1 AND data IS NULL))
) STRICT;

CREATE TABLE vault_requests(device_id TEXT NOT NULL REFERENCES receipt_namespaces(id),request_id TEXT NOT NULL,request_json TEXT NOT NULL,response_status INTEGER NOT NULL CHECK(response_status IN(200,409)),response_json TEXT NOT NULL,reference_sequence INTEGER NOT NULL CHECK(reference_sequence>=0),PRIMARY KEY(device_id,request_id)) STRICT;

CREATE TABLE mail_blobs(hash TEXT PRIMARY KEY NOT NULL CHECK(length(hash)=64),byte_length INTEGER NOT NULL CHECK(byte_length BETWEEN 0 AND 33554432),bytes BLOB NOT NULL,CHECK(length(bytes)=byte_length)) STRICT;

CREATE TABLE mail_remote_ids(account_id TEXT NOT NULL REFERENCES mail_objects(id),kind TEXT NOT NULL CHECK(kind IN('folder','message')),remote_id TEXT NOT NULL CHECK(length(remote_id) BETWEEN 1 AND 4096),object_id TEXT NOT NULL UNIQUE REFERENCES mail_objects(id),PRIMARY KEY(account_id,kind,remote_id)) STRICT;

CREATE TABLE mail_cursors(account_id TEXT NOT NULL REFERENCES mail_objects(id),scope TEXT NOT NULL,cursor_json TEXT NOT NULL CHECK(json_valid(cursor_json)),PRIMARY KEY(account_id,scope)) STRICT;

CREATE TABLE mail_message_search(object_id TEXT PRIMARY KEY NOT NULL REFERENCES mail_objects(id),text TEXT NOT NULL) STRICT;

CREATE TABLE mail_credentials(account_id TEXT PRIMARY KEY NOT NULL REFERENCES mail_objects(id),revision INTEGER NOT NULL CHECK(revision>0),encrypted_json TEXT NOT NULL CHECK(json_valid(encrypted_json))) STRICT;

CREATE TABLE material_entries(id TEXT PRIMARY KEY NOT NULL,kind TEXT NOT NULL CHECK(kind IN('note','file','bookmark')),version INTEGER NOT NULL CHECK(version>0),deleted INTEGER NOT NULL CHECK(deleted IN(0,1)),data TEXT,CHECK((deleted=0 AND data IS NOT NULL AND json_valid(data) AND json_type(data)='object') OR (deleted=1 AND data IS NULL))) STRICT;

CREATE TABLE material_requests(device_id TEXT NOT NULL REFERENCES receipt_namespaces(id),request_id TEXT NOT NULL,request_json TEXT NOT NULL,response_status INTEGER NOT NULL CHECK(response_status IN(200,409)),response_json TEXT NOT NULL,reference_sequence INTEGER NOT NULL CHECK(reference_sequence>=0),PRIMARY KEY(device_id,request_id)) STRICT;

CREATE TABLE material_blobs(hash TEXT PRIMARY KEY NOT NULL CHECK(length(hash)=64),byte_length INTEGER NOT NULL CHECK(byte_length BETWEEN 0 AND 33554432),bytes BLOB NOT NULL,CHECK(length(bytes)=byte_length)) STRICT;

CREATE TABLE "sync_changes"(
 sequence INTEGER PRIMARY KEY AUTOINCREMENT,record_id TEXT REFERENCES sync_records(id),
 version INTEGER NOT NULL CHECK(version>0),deleted INTEGER NOT NULL CHECK(deleted IN(0,1)),
 content TEXT,device_id TEXT NOT NULL REFERENCES receipt_namespaces(id),
 entity_type TEXT NOT NULL DEFAULT 'record' CHECK(entity_type IN('record','todo','event','series','finance','project','todo_series','vault','mail','material')),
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
 material_id TEXT REFERENCES material_entries(id),material_data TEXT,
 UNIQUE(material_id,version),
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
 OR(entity_type='material' AND material_id IS NOT NULL AND material_data IS NOT NULL AND json_valid(material_data) AND json_type(material_data)='object' AND record_id IS NULL AND todo_id IS NULL AND event_id IS NULL AND series_id IS NULL AND content IS NULL AND title IS NULL AND completed IS NULL AND event_data IS NULL AND series_data IS NULL)
 OR(entity_type='vault' AND vault_id IS NOT NULL AND vault_data IS NOT NULL AND json_valid(vault_data) AND json_type(vault_data)='object' AND record_id IS NULL AND todo_id IS NULL AND event_id IS NULL AND series_id IS NULL AND content IS NULL AND title IS NULL AND completed IS NULL AND event_data IS NULL AND series_data IS NULL)
 OR(entity_type='project' AND project_id IS NOT NULL AND record_id IS NULL AND todo_id IS NULL AND event_id IS NULL AND series_id IS NULL
 AND content IS NULL AND title IS NULL AND completed IS NULL AND event_data IS NULL AND series_data IS NULL
 AND((deleted=0 AND project_data IS NOT NULL AND json_valid(project_data) AND json_type(project_data)='object')OR(deleted=1 AND project_data IS NULL)))),
 CHECK((entity_type='mail' AND mail_id IS NOT NULL AND mail_data IS NOT NULL)OR(entity_type!='mail' AND mail_id IS NULL AND mail_data IS NULL)),
 CHECK((entity_type='material' AND material_id IS NOT NULL AND material_data IS NOT NULL)OR(entity_type!='material' AND material_id IS NULL AND material_data IS NULL)),
 CHECK((entity_type='vault' AND vault_id IS NOT NULL AND vault_data IS NOT NULL)OR(entity_type!='vault' AND vault_id IS NULL AND vault_data IS NULL)),
 CHECK((entity_type='todo_series' AND todo_series_id IS NOT NULL)OR(entity_type!='todo_series' AND todo_series_id IS NULL AND todo_series_data IS NULL)),
 CHECK((entity_type='project' AND project_id IS NOT NULL)OR(entity_type!='project' AND project_id IS NULL AND project_data IS NULL)),
 CHECK((entity_type='finance' AND finance_id IS NOT NULL AND finance_data IS NOT NULL)OR(entity_type!='finance' AND finance_id IS NULL AND finance_data IS NULL))
) STRICT;

CREATE TABLE mail_hosted_provisions(
 account_id TEXT PRIMARY KEY REFERENCES mail_objects(id),
 request_id TEXT NOT NULL,
 actor_id TEXT NOT NULL REFERENCES receipt_namespaces(id),
 generation TEXT NOT NULL,
 base_version INTEGER NOT NULL CHECK(base_version>0),
 address TEXT NOT NULL,
 encrypted_json TEXT NOT NULL,
 status TEXT NOT NULL CHECK(status IN('pending','complete')),
 receipt_json TEXT,
 UNIQUE(actor_id,request_id),
 CHECK((status='pending' AND receipt_json IS NULL) OR (status='complete' AND receipt_json IS NOT NULL))
) STRICT;

CREATE TABLE "mail_objects" (
    id TEXT PRIMARY KEY NOT NULL,
    kind TEXT NOT NULL CHECK(kind IN('account','folder','message')),
    version INTEGER NOT NULL CHECK(version>0),
    deleted INTEGER NOT NULL CHECK(deleted IN(0,1)),
    data TEXT,
    CHECK((deleted=0 AND data IS NOT NULL AND json_valid(data) AND json_type(data)='object') OR (deleted=1 AND data IS NULL))
) STRICT;

CREATE TABLE "mail_authorizations" (
    state_hash TEXT PRIMARY KEY NOT NULL CHECK(length(state_hash)=64),
    account_id TEXT NOT NULL REFERENCES mail_objects(id),
    account_version INTEGER NOT NULL CHECK(account_version>0),
    provider TEXT NOT NULL CHECK(provider IN('graph','gmail')),
    owner_session_hash BLOB NOT NULL CHECK(length(owner_session_hash)=32),
    client_id TEXT NOT NULL REFERENCES receipt_namespaces(id),
    generation TEXT NOT NULL CHECK(length(generation)=64),
    private_json TEXT NOT NULL CHECK(json_valid(private_json)),
    expires_at INTEGER NOT NULL,
    consumed INTEGER NOT NULL DEFAULT 0 CHECK(consumed IN(0,1))
) STRICT;

CREATE TABLE mail_effect_receipts (
    id TEXT PRIMARY KEY NOT NULL,
    account_id TEXT NOT NULL REFERENCES mail_objects(id),
    actor_device_id TEXT NOT NULL REFERENCES receipt_namespaces(id),
    reference_sequence INTEGER NOT NULL CHECK(reference_sequence>=0),
    observation_json TEXT NOT NULL CHECK(json_valid(observation_json)),
    response_json TEXT NOT NULL CHECK(json_valid(response_json))
) STRICT;

CREATE TABLE mail_requests (
    device_id TEXT NOT NULL REFERENCES receipt_namespaces(id),
    request_id TEXT NOT NULL,
    request_json TEXT NOT NULL CHECK(json_valid(request_json)),
    response_status INTEGER NOT NULL CHECK(response_status IN(200,409)),
    response_json TEXT NOT NULL CHECK(json_valid(response_json)),
    reference_sequence INTEGER NOT NULL CHECK(reference_sequence>=0),
    PRIMARY KEY(device_id,request_id)
) STRICT;

CREATE TABLE mail_sync_runs (
    actor_id TEXT NOT NULL REFERENCES receipt_namespaces(id),
    request_id TEXT NOT NULL,
    account_id TEXT NOT NULL REFERENCES mail_objects(id),
    generation TEXT NOT NULL CHECK(length(generation)=64),
    started_at INTEGER NOT NULL CHECK(started_at>0),
    finished_at INTEGER,
    state TEXT NOT NULL CHECK(state IN('running','complete','failed','interrupted')),
    error TEXT,
    PRIMARY KEY(actor_id,request_id),
    CHECK((state='running')=(finished_at IS NULL)),
    CHECK((state IN('failed','interrupted'))=(error IS NOT NULL))
) STRICT;

CREATE TABLE hub_settings (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    time_zone TEXT NOT NULL CHECK(length(time_zone) BETWEEN 1 AND 100)
) STRICT;

CREATE TABLE browser_entries (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    token_hash BLOB NOT NULL UNIQUE,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    agent TEXT
);

CREATE INDEX events_timed_range ON events(json_extract(data,'$.time.start_at'),json_extract(data,'$.time.end_at')) WHERE deleted=0;

CREATE INDEX events_date_range ON events(json_extract(data,'$.time.start_date'),json_extract(data,'$.time.end_date')) WHERE deleted=0;

CREATE INDEX calendar_series_live ON calendar_series(id COLLATE BINARY) WHERE deleted=0;

CREATE INDEX finance_receipt_reference ON finance_requests(reference_sequence);

CREATE INDEX finance_kind ON finance_entries(kind,id) WHERE deleted=0;

CREATE INDEX finance_dates ON finance_entries(json_extract(data,'$.date') DESC,json_extract(data,'$.minute') DESC,id) WHERE kind='transaction' AND deleted=0;

CREATE INDEX finance_categories ON finance_entries(json_extract(data,'$.category')) WHERE kind='transaction' AND deleted=0;

CREATE UNIQUE INDEX finance_budget ON finance_entries(json_extract(data,'$.month'),json_extract(data,'$.currency')) WHERE kind='budget' AND deleted=0;

CREATE INDEX finance_endpoint_accounts ON finance_endpoints(account_id,id);

CREATE INDEX finance_endpoint_dates ON finance_postings(endpoint_id,date,transaction_id);

CREATE UNIQUE INDEX finance_period_identity ON finance_entries(json_extract(data,'$.plan_id'),json_extract(data,'$.month')) WHERE kind='bill_period';

CREATE UNIQUE INDEX finance_period_transaction ON finance_entries(json_extract(data,'$.handling.transaction_id')) WHERE kind='bill_period';

CREATE INDEX finance_period_dates ON finance_entries(json_extract(data,'$.due_date'),id) WHERE kind='bill_period';

CREATE INDEX owner_sessions_client ON owner_sessions(client_id);

CREATE INDEX time_project_parent ON time_projects(json_extract(data,'$.parent_id')) WHERE deleted=0;

CREATE INDEX todo_parent ON todos(json_extract(relations,'$.parent_id')) WHERE deleted=0;

CREATE INDEX todo_primary_project ON todos(json_extract(relations,'$.primary_project_id')) WHERE deleted=0;

CREATE UNIQUE INDEX todo_occurrence_identity ON todos(json_extract(source,'$.series_id'),json_extract(source,'$.nominal_date')) WHERE source IS NOT NULL;


CREATE INDEX sync_changes_module_sequence ON sync_changes(
    CASE WHEN entity_type IN ('todo','event','series','project','todo_series')
        THEN 'time' ELSE entity_type END,
    sequence
);

CREATE UNIQUE INDEX mail_sync_account_running ON mail_sync_runs(account_id) WHERE state='running';

CREATE INDEX mail_sync_account_history ON mail_sync_runs(account_id, started_at DESC);

INSERT INTO sync_history(singleton,generation) VALUES(1,lower(hex(randomblob(32))));
INSERT INTO owner_login_limit VALUES(1,0,0);
INSERT INTO hub_settings VALUES(1,'Asia/Hong_Kong');
