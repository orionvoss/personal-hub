-- One owner-wide time zone. A receipt must always replay in its original business day.
CREATE TABLE hub_settings (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    time_zone TEXT NOT NULL CHECK(length(time_zone) BETWEEN 1 AND 100)
) STRICT;
INSERT INTO hub_settings (singleton, time_zone) VALUES (1, 'Asia/Hong_Kong');

ALTER TABLE finance_requests ADD COLUMN time_zone TEXT NOT NULL DEFAULT 'Asia/Hong_Kong';
