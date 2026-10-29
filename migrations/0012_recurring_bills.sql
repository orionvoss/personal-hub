-- Expand the finite finance authority; preserve all old rows, requests and receipts.
-- Independent finance aggregates; integer amounts in canonical storage JSON.
CREATE TABLE finance_entries_v12(
 id TEXT PRIMARY KEY NOT NULL,
 kind TEXT NOT NULL CHECK(kind IN ('account','transaction','budget','bill_plan','bill_period')),
 version INTEGER NOT NULL CHECK(version>0),deleted INTEGER NOT NULL CHECK(deleted IN(0,1)),
 data TEXT,created_at TEXT NOT NULL,updated_at TEXT NOT NULL,
 CHECK((deleted=0 AND data IS NOT NULL AND json_valid(data) AND json_type(data)='object') OR (deleted=1 AND data IS NULL))
) STRICT;




-- Permanent identity registry. Removing a current configuration never reinterprets history.
CREATE TABLE finance_endpoints_v12(
 id TEXT PRIMARY KEY NOT NULL,account_id TEXT NOT NULL REFERENCES finance_entries_v12(id),currency TEXT NOT NULL
) STRICT;

-- Derived indexed projection, atomically replaced with its transaction aggregate.
CREATE TABLE finance_postings_v12(
 transaction_id TEXT NOT NULL REFERENCES finance_entries_v12(id),endpoint_id TEXT NOT NULL REFERENCES finance_endpoints_v12(id),
 date TEXT NOT NULL,delta INTEGER NOT NULL CHECK(delta!=0),
 PRIMARY KEY(transaction_id,endpoint_id)
) STRICT;

CREATE TABLE sync_changes_v12(
 sequence INTEGER PRIMARY KEY AUTOINCREMENT,record_id TEXT REFERENCES sync_records(id),
 version INTEGER NOT NULL CHECK(version>0),deleted INTEGER NOT NULL CHECK(deleted IN(0,1)),
 content TEXT,device_id TEXT NOT NULL REFERENCES devices(id),
 entity_type TEXT NOT NULL DEFAULT 'record' CHECK(entity_type IN('record','todo','event','series','finance')),
 todo_id TEXT REFERENCES todos(id),title TEXT,completed INTEGER,event_id TEXT REFERENCES events(id),event_data TEXT,
 series_id TEXT REFERENCES calendar_series(id),series_data TEXT,
 deadline TEXT CHECK(deadline IS NULL OR(entity_type='todo' AND deleted=0 AND json_valid(deadline) AND json_type(deadline)='object')),
 plan TEXT CHECK(plan IS NULL OR(entity_type='todo' AND deleted=0 AND json_valid(plan) AND json_type(plan)='object')),
 finance_id TEXT REFERENCES finance_entries_v12(id),finance_data TEXT,
 UNIQUE(record_id,version),UNIQUE(todo_id,version),UNIQUE(event_id,version),UNIQUE(series_id,version),UNIQUE(finance_id,version),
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
 AND finance_data IS NOT NULL AND json_valid(finance_data) AND json_type(finance_data)='object')),
 CHECK((entity_type='finance' AND finance_id IS NOT NULL AND finance_data IS NOT NULL)OR(entity_type!='finance' AND finance_id IS NULL AND finance_data IS NULL))
) STRICT;
INSERT INTO finance_entries_v12 SELECT * FROM finance_entries;
INSERT INTO finance_endpoints_v12 SELECT * FROM finance_endpoints;
INSERT INTO finance_postings_v12 SELECT * FROM finance_postings;
INSERT INTO sync_changes_v12 SELECT * FROM sync_changes ORDER BY sequence;
DROP TABLE sync_changes;
DROP TABLE finance_postings;
DROP TABLE finance_endpoints;
DROP TABLE finance_entries;
ALTER TABLE finance_entries_v12 RENAME TO finance_entries;
ALTER TABLE finance_endpoints_v12 RENAME TO finance_endpoints;
ALTER TABLE finance_postings_v12 RENAME TO finance_postings;
ALTER TABLE sync_changes_v12 RENAME TO sync_changes;
CREATE INDEX finance_kind ON finance_entries(kind,id) WHERE deleted=0;
CREATE INDEX finance_dates ON finance_entries(json_extract(data,'$.date') DESC,json_extract(data,'$.minute') DESC,id) WHERE kind='transaction' AND deleted=0;
CREATE INDEX finance_categories ON finance_entries(json_extract(data,'$.category')) WHERE kind='transaction' AND deleted=0;
CREATE UNIQUE INDEX finance_budget ON finance_entries(json_extract(data,'$.month'),json_extract(data,'$.currency')) WHERE kind='budget' AND deleted=0;
CREATE INDEX finance_endpoint_accounts ON finance_endpoints(account_id,id);
CREATE INDEX finance_endpoint_dates ON finance_postings(endpoint_id,date,transaction_id);
CREATE UNIQUE INDEX finance_period_identity ON finance_entries(json_extract(data,'$.plan_id'),json_extract(data,'$.month')) WHERE kind='bill_period';
CREATE UNIQUE INDEX finance_period_transaction ON finance_entries(json_extract(data,'$.handling.transaction_id')) WHERE kind='bill_period';
CREATE INDEX finance_period_dates ON finance_entries(json_extract(data,'$.due_date'),id) WHERE kind='bill_period';
