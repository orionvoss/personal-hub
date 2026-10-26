-- One optional timed plan in the same todo authority and immutable history.
-- Old requests, receipts and snapshots retain their exact stored meaning.
ALTER TABLE todos ADD COLUMN plan TEXT
    CHECK(plan IS NULL OR (deleted=0 AND json_valid(plan) AND json_type(plan)='object'));
ALTER TABLE sync_changes ADD COLUMN plan TEXT
    CHECK(plan IS NULL OR (entity_type='todo' AND deleted=0 AND json_valid(plan) AND json_type(plan)='object'));
