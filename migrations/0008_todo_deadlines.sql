-- Deadline belongs to todo authority and its immutable historical snapshots.
-- Preserve old current rows, canonical request bytes and original receipt bytes.
ALTER TABLE todos ADD COLUMN deadline TEXT
    CHECK(deadline IS NULL OR (deleted=0 AND json_valid(deadline) AND json_type(deadline)='object'));
ALTER TABLE sync_changes ADD COLUMN deadline TEXT
    CHECK(deadline IS NULL OR (entity_type='todo' AND deleted=0 AND json_valid(deadline) AND json_type(deadline)='object'));
