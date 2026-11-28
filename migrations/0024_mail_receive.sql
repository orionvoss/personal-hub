-- This migration runs only during fresh initialization, before any authority
-- rows, sync history, request receipts or foreign-key references are written.
DROP TABLE mail_send_claims;
DROP TABLE mail_draft_links;
DROP TABLE mail_effect_receipts;
DROP TABLE mail_requests;

CREATE TABLE mail_objects_v24 (
    id TEXT PRIMARY KEY NOT NULL,
    kind TEXT NOT NULL CHECK(kind IN('account','folder','message')),
    version INTEGER NOT NULL CHECK(version>0),
    deleted INTEGER NOT NULL CHECK(deleted IN(0,1)),
    data TEXT,
    CHECK((deleted=0 AND data IS NOT NULL AND json_valid(data) AND json_type(data)='object') OR (deleted=1 AND data IS NULL))
) STRICT;
DROP TABLE mail_objects;
ALTER TABLE mail_objects_v24 RENAME TO mail_objects;

CREATE TABLE mail_authorizations_v24 (
    state_hash TEXT PRIMARY KEY NOT NULL CHECK(length(state_hash)=64),
    account_id TEXT NOT NULL REFERENCES mail_objects(id),
    account_version INTEGER NOT NULL CHECK(account_version>0),
    provider TEXT NOT NULL CHECK(provider IN('graph','gmail')),
    owner_session_hash BLOB NOT NULL CHECK(length(owner_session_hash)=32),
    client_id TEXT NOT NULL REFERENCES devices(id),
    generation TEXT NOT NULL CHECK(length(generation)=64),
    private_json TEXT NOT NULL CHECK(json_valid(private_json)),
    expires_at INTEGER NOT NULL,
    consumed INTEGER NOT NULL DEFAULT 0 CHECK(consumed IN(0,1))
) STRICT;
DROP TABLE mail_authorizations;
ALTER TABLE mail_authorizations_v24 RENAME TO mail_authorizations;

CREATE TABLE mail_effect_receipts (
    id TEXT PRIMARY KEY NOT NULL,
    account_id TEXT NOT NULL REFERENCES mail_objects(id),
    actor_device_id TEXT NOT NULL REFERENCES devices(id),
    reference_sequence INTEGER NOT NULL CHECK(reference_sequence>=0),
    observation_json TEXT NOT NULL CHECK(json_valid(observation_json)),
    response_json TEXT NOT NULL CHECK(json_valid(response_json))
) STRICT;

CREATE TABLE mail_requests (
    device_id TEXT NOT NULL REFERENCES devices(id),
    request_id TEXT NOT NULL,
    request_json TEXT NOT NULL CHECK(json_valid(request_json)),
    response_status INTEGER NOT NULL CHECK(response_status IN(200,409)),
    response_json TEXT NOT NULL CHECK(json_valid(response_json)),
    reference_sequence INTEGER NOT NULL CHECK(reference_sequence>=0),
    PRIMARY KEY(device_id,request_id)
) STRICT;

CREATE TABLE mail_sync_runs (
    actor_id TEXT NOT NULL REFERENCES devices(id),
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
CREATE UNIQUE INDEX mail_sync_account_running ON mail_sync_runs(account_id) WHERE state='running';
CREATE INDEX mail_sync_account_history ON mail_sync_runs(account_id, started_at DESC);
