REVOKE SELECT ON ledger_transaction, posting FROM restore_validator;
REVOKE SELECT (user_id, id, kind) ON account FROM restore_validator;
REVOKE SELECT (user_id, ledger_sequence, ledger_hash) ON person FROM restore_validator;
DROP POLICY everyone ON person;
