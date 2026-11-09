-- A migrated account requires an explicit local conversion before it can log in.
-- Keep its epoch and the original session rows, but retire the password verifier.
CREATE TABLE owner_access (
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    verifier BLOB CHECK(verifier IS NULL OR length(verifier)=32),
    epoch INTEGER NOT NULL CHECK(epoch>0)
) STRICT;
INSERT INTO owner_access(singleton,verifier,epoch)
SELECT singleton,NULL,epoch FROM owner_account;
DROP TABLE owner_account;
UPDATE owner_sessions SET revoked=1 WHERE revoked=0;
