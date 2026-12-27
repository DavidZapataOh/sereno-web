DROP TRIGGER advance_ledger ON ledger_transaction;
DROP FUNCTION advance_ledger;
GRANT INSERT ON person TO app_api, app_worker;
ALTER TABLE person DROP COLUMN ledger_sequence, DROP COLUMN ledger_hash;
