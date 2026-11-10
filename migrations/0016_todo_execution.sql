-- Preserve prior snapshots and receipts: absent execution details remain NULL.
ALTER TABLE todos ADD COLUMN extra_plans TEXT CHECK(extra_plans IS NULL OR
 (deleted=0 AND plan IS NOT NULL AND json_valid(extra_plans) AND json_type(extra_plans)='array' AND json_array_length(extra_plans) BETWEEN 1 AND 31));
ALTER TABLE todos ADD COLUMN completed_at TEXT CHECK(completed_at IS NULL OR
 (deleted=0 AND completed=1 AND length(completed_at)=30));
ALTER TABLE sync_changes ADD COLUMN todo_extra_plans TEXT CHECK(todo_extra_plans IS NULL OR
 (entity_type='todo' AND deleted=0 AND plan IS NOT NULL AND json_valid(todo_extra_plans) AND json_type(todo_extra_plans)='array' AND json_array_length(todo_extra_plans) BETWEEN 1 AND 31));
ALTER TABLE sync_changes ADD COLUMN todo_completed_at TEXT CHECK(todo_completed_at IS NULL OR
 (entity_type='todo' AND deleted=0 AND completed=1 AND length(todo_completed_at)=30));
