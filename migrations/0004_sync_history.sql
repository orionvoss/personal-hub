-- A history identity survives ordinary restarts; formal restore replaces it.
CREATE TABLE sync_history (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    generation TEXT NOT NULL CHECK (length(generation) = 64 AND generation NOT GLOB '*[^0-9a-f]*'),
    restored_from_generation TEXT,
    restored_from_backup TEXT,
    restored_at_utc TEXT,
    baseline_sequence INTEGER NOT NULL DEFAULT 0 CHECK (baseline_sequence >= 0),
    CHECK ((restored_from_generation IS NULL AND restored_from_backup IS NULL AND restored_at_utc IS NULL AND baseline_sequence = 0)
        OR (restored_from_generation IS NOT NULL AND length(restored_from_generation) = 64
            AND restored_from_backup IS NOT NULL AND length(restored_from_backup) = 64 AND restored_at_utc IS NOT NULL))
) STRICT;

-- This random identifier separates histories; it is not a credential.
INSERT INTO sync_history (singleton, generation) VALUES (1, lower(hex(randomblob(32))));

ALTER TABLE devices ADD COLUMN baseline_required INTEGER NOT NULL DEFAULT 0 CHECK (baseline_required IN (0, 1));
ALTER TABLE devices ADD COLUMN baseline_seen_cursor INTEGER NOT NULL DEFAULT -1 CHECK (baseline_seen_cursor >= -1);
