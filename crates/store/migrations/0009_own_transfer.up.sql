-- The fingerprints of the numbers, phones and keys by which sources name each of the person's accounts, made as
-- posting.counterparty_hmac is. A phone names every wallet opened with it.
CREATE TABLE account_identifier (
  user_id uuid NOT NULL REFERENCES person ON DELETE CASCADE,
  identifier_hmac bytea NOT NULL CHECK (octet_length(identifier_hmac) = 32),
  account_id uuid NOT NULL,
  created_at timestamptz NOT NULL DEFAULT now(),
  removed_at timestamptz,
  PRIMARY KEY (user_id, identifier_hmac, account_id),
  FOREIGN KEY (user_id, account_id) REFERENCES account
);

-- Transactions that say what another one was, by moving it out of `unclassified` on its own day. other_side is the
-- other half of a transfer between the person's own accounts.
CREATE TABLE classification (
  user_id uuid NOT NULL REFERENCES person ON DELETE CASCADE,
  sequence bigint NOT NULL,
  about bigint NOT NULL,
  other_side bigint NOT NULL,
  decided_by text NOT NULL CHECK (decided_by IN ('rule', 'person')),
  PRIMARY KEY (user_id, sequence),
  FOREIGN KEY (user_id, sequence) REFERENCES ledger_transaction,
  FOREIGN KEY (user_id, about) REFERENCES ledger_transaction,
  FOREIGN KEY (user_id, other_side) REFERENCES ledger_transaction,
  CHECK (about < sequence AND other_side < sequence AND about <> other_side)
);
CREATE INDEX classification_about_idx ON classification (user_id, about);

-- Pairs that the person said are not a transfer.
CREATE TABLE rejected_transfer (
  user_id uuid NOT NULL REFERENCES person ON DELETE CASCADE,
  left_sequence bigint NOT NULL,
  arrived_sequence bigint NOT NULL,
  created_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (user_id, left_sequence, arrived_sequence),
  FOREIGN KEY (user_id, left_sequence) REFERENCES ledger_transaction,
  FOREIGN KEY (user_id, arrived_sequence) REFERENCES ledger_transaction
);

DO $$
DECLARE
  user_table text;
BEGIN
  FOREACH user_table IN ARRAY ARRAY['account_identifier', 'classification', 'rejected_transfer'] LOOP
    EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', user_table);
    EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', user_table);
    EXECUTE format('CREATE POLICY own_rows ON %I USING (user_id = current_setting(''app.user_id'')::uuid)', user_table);
    EXECUTE format('GRANT SELECT, INSERT ON %I TO app_api, app_worker', user_table);
  END LOOP;
END
$$;
GRANT UPDATE (removed_at) ON account_identifier TO app_api, app_worker;
CREATE TRIGGER never_updated BEFORE UPDATE ON classification
  FOR EACH ROW EXECUTE FUNCTION refuse_change();
CREATE TRIGGER never_deleted BEFORE DELETE ON classification
  FOR EACH ROW WHEN (pg_trigger_depth() = 0) EXECUTE FUNCTION refuse_change();
CREATE TRIGGER never_truncated BEFORE TRUNCATE ON classification
  FOR EACH STATEMENT EXECUTE FUNCTION refuse_change();
