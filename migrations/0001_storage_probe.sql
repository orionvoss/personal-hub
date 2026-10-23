-- Internal persistence acceptance fixture only; not a business domain.
-- Normal startup creates this empty table and never inserts demonstration data.
CREATE TABLE _storage_probe (
    id INTEGER PRIMARY KEY,
    value TEXT NOT NULL
) STRICT;
