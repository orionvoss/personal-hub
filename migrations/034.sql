-- A successful Worker retry must still be recognizable after removing the
-- message, its envelope and even the mailbox that originally accepted it.
CREATE TABLE mail_deleted_deliveries(
    source_hash TEXT PRIMARY KEY CHECK(length(source_hash)=64),
    mime_hash TEXT NOT NULL CHECK(length(mime_hash)=64),
    envelope_hash TEXT NOT NULL CHECK(length(envelope_hash)=64)
) STRICT, WITHOUT ROWID;
CREATE INDEX mail_trash_expiry ON mail_objects(json_extract(data,'$.trashed_at'))
    WHERE kind='message' AND deleted=0 AND json_extract(data,'$.trashed_at') IS NOT NULL;
