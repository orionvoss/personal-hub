-- Existing receipts retain the original To-recipient rule. New commands name
-- their rule explicitly, without rewriting canonical requests or responses.
ALTER TABLE mail_requests ADD COLUMN rule_version INTEGER NOT NULL DEFAULT 1
 CHECK(rule_version IN (1,2));
