-- Access authorization is independent of the permanent client/receipt namespace.
-- Existing device hashes are retained as historical material, never accepted as login.
CREATE TABLE owner_account (
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    username TEXT NOT NULL CHECK(length(username) BETWEEN 1 AND 64),
    salt BLOB NOT NULL CHECK(length(salt)=16),
    verifier BLOB NOT NULL CHECK(length(verifier)=32),
    epoch INTEGER NOT NULL CHECK(epoch>0)
) STRICT;
CREATE TABLE owner_login_limit (
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    window_start INTEGER NOT NULL CHECK(window_start>=0),
    attempts INTEGER NOT NULL CHECK(attempts>=0)
) STRICT;
INSERT INTO owner_login_limit VALUES(1,0,0);
CREATE TABLE owner_sessions (
    token_hash BLOB PRIMARY KEY NOT NULL CHECK(length(token_hash)=32),
    client_id TEXT NOT NULL REFERENCES devices(id),
    epoch INTEGER NOT NULL CHECK(epoch>0),
    program INTEGER NOT NULL CHECK(program IN(0,1)),
    csrf TEXT NOT NULL CHECK(length(csrf)=64 AND csrf NOT GLOB '*[^0-9a-f]*'),
    created_at INTEGER NOT NULL CHECK(created_at>=0),
    last_seen INTEGER NOT NULL CHECK(last_seen>=created_at),
    expires_at INTEGER NOT NULL CHECK(expires_at>created_at),
    revoked INTEGER NOT NULL DEFAULT 0 CHECK(revoked IN(0,1))
) STRICT;
CREATE INDEX owner_sessions_client ON owner_sessions(client_id);
CREATE TABLE sync_conflicts (
    id TEXT PRIMARY KEY NOT NULL CHECK(length(id)=64),
    client_id TEXT NOT NULL REFERENCES devices(id),
    entity_type TEXT NOT NULL CHECK(entity_type IN('record','todo','event','series','finance')),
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
CREATE INDEX sync_conflicts_entity ON sync_conflicts(entity_type,entity_id);
CREATE TABLE sync_decisions (
    id TEXT NOT NULL,
    conflict_id TEXT NOT NULL REFERENCES sync_conflicts(id),
    client_id TEXT NOT NULL REFERENCES devices(id),
    generation TEXT NOT NULL CHECK(length(generation)=64),
    decision_json TEXT NOT NULL CHECK(json_valid(decision_json)),
    result_status INTEGER CHECK(result_status IN(200,409)),
    result_json TEXT CHECK(result_json IS NULL OR json_valid(result_json)),
    PRIMARY KEY(client_id,id),
    CHECK((result_status IS NULL)=(result_json IS NULL))
) STRICT;
