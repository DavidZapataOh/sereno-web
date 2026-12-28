-- In a restored copy, restore_validator reads who there is and checks each ledger as its person would see it. It reads
-- no description it could open: those are encrypted, and it has no key.
CREATE POLICY everyone ON person FOR SELECT TO restore_validator USING (true);
GRANT SELECT (user_id, ledger_sequence, ledger_hash) ON person TO restore_validator;
GRANT SELECT (user_id, id, kind) ON account TO restore_validator;
GRANT SELECT ON ledger_transaction, posting TO restore_validator;
