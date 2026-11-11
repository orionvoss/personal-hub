-- Expand receipt-selected mail rules without changing any historical JSON.
CREATE TABLE mail_requests_v23(
 device_id TEXT NOT NULL REFERENCES devices(id),
 request_id TEXT NOT NULL,
 request_json TEXT NOT NULL,
 response_status INTEGER NOT NULL CHECK(response_status IN(200,409)),
 response_json TEXT NOT NULL,
 reference_sequence INTEGER NOT NULL CHECK(reference_sequence>=0),
 rule_version INTEGER NOT NULL CHECK(rule_version IN(1,2,3)),
 PRIMARY KEY(device_id,request_id)
) STRICT;
INSERT INTO mail_requests_v23 SELECT device_id,request_id,request_json,response_status,response_json,reference_sequence,rule_version FROM mail_requests;
DROP TABLE mail_requests;
ALTER TABLE mail_requests_v23 RENAME TO mail_requests;

CREATE TABLE mail_authorizations_v23(
 state_hash TEXT PRIMARY KEY NOT NULL CHECK(length(state_hash)=64),
 account_id TEXT NOT NULL REFERENCES mail_objects(id),
 account_version INTEGER NOT NULL CHECK(account_version>0),
 provider TEXT NOT NULL CHECK(provider IN('graph','gmail','cloud_mail')),
 owner_session_hash BLOB NOT NULL CHECK(length(owner_session_hash)=32),
 client_id TEXT NOT NULL REFERENCES devices(id),
 generation TEXT NOT NULL CHECK(length(generation)=64),
 private_json TEXT NOT NULL CHECK(json_valid(private_json)),
 expires_at INTEGER NOT NULL,
 consumed INTEGER NOT NULL DEFAULT 0 CHECK(consumed IN(0,1))
) STRICT;
INSERT INTO mail_authorizations_v23 SELECT * FROM mail_authorizations;
DROP TABLE mail_authorizations;
ALTER TABLE mail_authorizations_v23 RENAME TO mail_authorizations;

-- The encrypted provisioning claim is durable before Mox is invoked. It is
-- separate from the public mailbox history and never contains a plaintext key.
CREATE TABLE mail_hosted_provisions(
 account_id TEXT PRIMARY KEY REFERENCES mail_objects(id),
 request_id TEXT NOT NULL,
 actor_id TEXT NOT NULL,
 generation TEXT NOT NULL,
 base_version INTEGER NOT NULL CHECK(base_version>0),
 address TEXT NOT NULL,
 encrypted_json TEXT NOT NULL,
 status TEXT NOT NULL CHECK(status IN('pending','complete')),
 receipt_json TEXT,
 UNIQUE(actor_id,request_id),
 CHECK((status='pending' AND receipt_json IS NULL) OR (status='complete' AND receipt_json IS NOT NULL))
) STRICT;
