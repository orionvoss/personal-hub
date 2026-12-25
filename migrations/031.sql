DROP VIEW unused_material_blobs;
CREATE VIEW unused_material_blobs AS
SELECT hash,byte_length,uploaded_at<=unixepoch()-86400 AS eligible
FROM material_blobs WHERE hash NOT IN (
 SELECT json_extract(data,'$.file.hash') FROM material_entries WHERE kind='file' AND deleted=0
);
CREATE TRIGGER material_detach AFTER UPDATE ON material_entries
WHEN OLD.kind='file' AND OLD.deleted=0 AND
 (NEW.deleted OR json_extract(OLD.data,'$.file.hash') IS NOT json_extract(NEW.data,'$.file.hash'))
BEGIN
 UPDATE material_blobs SET uploaded_at=unixepoch() WHERE hash=json_extract(OLD.data,'$.file.hash');
END;
UPDATE material_blobs SET uploaded_at=unixepoch() WHERE hash IN
 (SELECT json_extract(material_data,'$.data.file.hash') FROM object_changes WHERE entity_type='material');
CREATE TABLE collected_files(hash TEXT PRIMARY KEY NOT NULL CHECK(length(hash)=64),
 byte_length INTEGER NOT NULL CHECK(byte_length BETWEEN 0 AND 33554432)) STRICT;
CREATE TABLE history_checkpoint(singleton INTEGER PRIMARY KEY CHECK(singleton=1),
 through_sequence INTEGER NOT NULL CHECK(through_sequence>0),
 removed INTEGER NOT NULL CHECK(removed>=0), digest TEXT NOT NULL CHECK(length(digest)=64)) STRICT;
CREATE TABLE expired_requests(domain TEXT NOT NULL,receipt_namespace TEXT NOT NULL REFERENCES receipt_namespaces(id),
 request_id TEXT NOT NULL,PRIMARY KEY(domain,receipt_namespace,request_id)) STRICT, WITHOUT ROWID;
CREATE TABLE mail_parts(hash TEXT PRIMARY KEY NOT NULL CHECK(length(hash)=64),
 byte_length INTEGER NOT NULL CHECK(byte_length BETWEEN 0 AND 33554432),
 mime_hash TEXT NOT NULL REFERENCES mail_blobs(hash), part_index INTEGER NOT NULL CHECK(part_index>=0)) STRICT;

-- A virtual search projection shares the canonical body and live tags.
DROP TABLE mail_message_search;
CREATE VIEW mail_message_search AS
SELECT id AS object_id, lower(
 json_extract(data,'$.subject') || char(10) ||
 coalesce((SELECT json_extract(CAST(bytes AS TEXT),'$.text') FROM mail_blobs
           WHERE hash=json_extract(o.data,'$.body.hash')),'') ||
 coalesce(char(10)||json_extract(data,'$.from.name')||char(10)||json_extract(data,'$.from.address'),'') ||
 coalesce((SELECT group_concat(char(10)||json_extract(value,'$.name')||char(10)||json_extract(value,'$.address'),'')
           FROM json_each(o.data,'$.to')),'') ||
 coalesce((SELECT group_concat(char(10)||json_extract(value,'$.name')||char(10)||json_extract(value,'$.address'),'')
           FROM json_each(o.data,'$.cc')),'') ||
 coalesce((SELECT group_concat(char(10)||json_extract(value,'$.name')||char(10)||json_extract(value,'$.address'),'')
           FROM json_each(o.data,'$.bcc')),'') ||
 coalesce((SELECT group_concat(char(10)||json_extract(value,'$.name')||char(10)||json_extract(value,'$.address'),'')
           FROM json_each(o.data,'$.reply_to')),'') ||
 coalesce((SELECT group_concat(char(10)||value,'') FROM json_each(o.data,'$.local.tags')),'')
) AS text FROM mail_objects o WHERE kind='message' AND deleted=0;
CREATE INDEX mail_parts_mime ON mail_parts(mime_hash);
