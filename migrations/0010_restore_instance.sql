-- File-format boundary for the new canonical restore_instance operation.
-- Layout is unchanged: history/receipts before schema 10 cannot contain it.
-- All pending migrations and this version marker commit atomically.
SELECT 1;
