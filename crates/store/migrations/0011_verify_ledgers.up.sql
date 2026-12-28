-- restore_validator lists people and checks each ledger as its person would see it, in restored copies: the
-- infrastructure keeps it from signing in to the database in use. It sees amounts and days, but descriptions encrypted.
CREATE POLICY everyone ON person FOR SELECT TO restore_validator USING (true);
GRANT SELECT (user_id, ledger_sequence, ledger_hash) ON person TO restore_validator;
GRANT SELECT (user_id, id, kind) ON account TO restore_validator;
GRANT SELECT ON ledger_transaction, posting TO restore_validator;
