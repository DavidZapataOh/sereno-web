DROP TRIGGER advance_ledger ON ledger_transaction;
DROP FUNCTION advance_ledger;
ALTER TABLE person DROP COLUMN ledger_sequence, DROP COLUMN ledger_hash;
