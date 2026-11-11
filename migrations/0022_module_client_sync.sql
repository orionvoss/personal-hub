-- Existing clients remain on the complete protocol-14 stream.
ALTER TABLE devices ADD COLUMN sync_scope TEXT NOT NULL DEFAULT 'all'
    CHECK (sync_scope IN ('all','time','finance','material','mail','vault'));
ALTER TABLE devices ADD COLUMN baseline_target INTEGER NOT NULL DEFAULT 0
    CHECK (baseline_target >= 0);

-- Each app seeks its own stream without reading other modules' large snapshots.
CREATE INDEX sync_changes_module_sequence ON sync_changes(
    CASE WHEN entity_type IN ('todo','event','series','project','todo_series')
        THEN 'time' ELSE entity_type END,
    sequence
);
