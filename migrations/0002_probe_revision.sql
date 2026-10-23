-- A small real schema evolution so upgrades from version 1 can be exercised.
ALTER TABLE _storage_probe
    ADD COLUMN revision INTEGER NOT NULL DEFAULT 1 CHECK (revision > 0);
