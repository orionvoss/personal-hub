-- Legacy accounts and mail remain readable, but no longer hold login secrets.
DELETE FROM mail_credentials WHERE account_id IN (
    SELECT id FROM mail_objects WHERE kind='account' AND json_extract(data,'$.provider')='hosted'
);
DELETE FROM mail_cursors WHERE account_id IN (
    SELECT id FROM mail_objects WHERE kind='account' AND json_extract(data,'$.provider')='hosted'
);
DROP TABLE mail_hosted_provisions;

CREATE TABLE mail_inbound_routes(
    account_id TEXT PRIMARY KEY REFERENCES mail_objects(id),
    address TEXT NOT NULL UNIQUE,
    enabled_since_ms INTEGER CHECK(enabled_since_ms>0)
) STRICT;
CREATE INDEX mail_delivery_lookup ON mail_remote_ids(remote_id) WHERE kind='message';
