-- The double-entry ledger. A transaction is written once, whole and balanced; a mistake is reversed, never edited.
--
-- Two times: value_date is when it happened; sequence and recorded_at are when Sereno learned of it. A person's
-- transactions are numbered from 1 without gaps, so what Sereno knew at any moment is everything up to a number.

CREATE TABLE ledger_transaction (
  user_id uuid NOT NULL REFERENCES person ON DELETE CASCADE,
  sequence bigint NOT NULL CHECK (sequence > 0),
  id uuid NOT NULL,
  recorded_at timestamptz NOT NULL,
  value_date date NOT NULL,
  kind text NOT NULL CHECK (kind IN ('standard', 'opening_balance', 'allocation', 'internal_transfer', 'fx_conversion', 'reversal')),
  reverses bigint CHECK (reverses < sequence),
  -- The description, encrypted by the application with the person's key.
  sealed bytea,
  -- SHA-256 of the previous transaction's hash and this one's contents (ledger::BalancedTransaction::link).
  hash bytea NOT NULL CHECK (octet_length(hash) = 32),
  PRIMARY KEY (user_id, sequence),
  UNIQUE (user_id, id),
  -- A transaction is reversed once.
  UNIQUE (user_id, reverses),
  FOREIGN KEY (user_id, reverses) REFERENCES ledger_transaction,
  CHECK ((kind = 'reversal') = (reverses IS NOT NULL))
);

CREATE TABLE posting (
  user_id uuid NOT NULL REFERENCES person ON DELETE CASCADE,
  sequence bigint NOT NULL,
  position smallint NOT NULL CHECK (position > 0),
  account_id uuid NOT NULL,
  currency text NOT NULL,
  -- Debit positive, credit negative.
  amount_minor bigint NOT NULL CHECK (amount_minor <> 0),
  -- The transaction's, repeated for the balance index.
  value_date date NOT NULL,
  business_id uuid,
  category text CHECK (category ~ '^[a-z0-9_.]+$'),
  purpose_id uuid,
  contract_id uuid,
  counterparty_hmac bytea CHECK (octet_length(counterparty_hmac) = 32),
  PRIMARY KEY (user_id, sequence, position),
  FOREIGN KEY (user_id, sequence) REFERENCES ledger_transaction,
  FOREIGN KEY (user_id, account_id, currency) REFERENCES account (user_id, id, currency),
  FOREIGN KEY (user_id, business_id) REFERENCES business,
  FOREIGN KEY (user_id, purpose_id) REFERENCES purpose,
  FOREIGN KEY (user_id, contract_id) REFERENCES contract
);
-- Every column a balance reads, so it never visits the table.
CREATE INDEX posting_balance_idx ON posting (user_id, account_id, currency, value_date, sequence) INCLUDE (amount_minor);

-- A transaction's postings arrive in one statement and sum zero in each currency, money set aside (memo accounts)
-- apart from real money.
CREATE FUNCTION check_postings() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
  IF EXISTS (
    SELECT FROM new_posting n
    JOIN public.account a ON a.user_id = n.user_id AND a.id = n.account_id
    GROUP BY n.user_id, n.sequence, n.currency, a.kind = 'memo'
    HAVING sum(n.amount_minor) <> 0
  ) OR EXISTS (
    SELECT FROM (SELECT user_id, sequence, count(*) AS legs FROM new_posting GROUP BY user_id, sequence) n
    WHERE n.legs <> (SELECT count(*) FROM public.posting p WHERE p.user_id = n.user_id AND p.sequence = n.sequence)
  ) OR EXISTS (
    SELECT FROM new_posting n
    JOIN public.ledger_transaction t ON t.user_id = n.user_id AND t.sequence = n.sequence
    WHERE t.value_date <> n.value_date
  ) THEN
    RAISE EXCEPTION 'a transaction must be posted whole and balanced'
      USING ERRCODE = 'check_violation', CONSTRAINT = 'posting_balanced';
  END IF;
  RETURN NULL;
END
$$;
CREATE TRIGGER posting_balanced AFTER INSERT ON posting
  REFERENCING NEW TABLE AS new_posting
  FOR EACH STATEMENT EXECUTE FUNCTION check_postings();

CREATE FUNCTION check_has_postings() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
  IF NOT EXISTS (SELECT FROM public.posting p WHERE p.user_id = NEW.user_id AND p.sequence = NEW.sequence) THEN
    RAISE EXCEPTION 'a transaction needs postings'
      USING ERRCODE = 'check_violation', CONSTRAINT = 'ledger_transaction_has_postings';
  END IF;
  RETURN NULL;
END
$$;
CREATE CONSTRAINT TRIGGER ledger_transaction_has_postings AFTER INSERT ON ledger_transaction
  DEFERRABLE INITIALLY DEFERRED
  FOR EACH ROW EXECUTE FUNCTION check_has_postings();

-- Holds for the tables' owner too. Erasing a person still works: its cascade deletes from inside a trigger.
CREATE FUNCTION refuse_change() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
  RAISE EXCEPTION '% is append-only', TG_TABLE_NAME USING ERRCODE = 'restrict_violation';
END
$$;
CREATE TRIGGER append_only BEFORE UPDATE OR DELETE ON ledger_transaction
  FOR EACH ROW WHEN (pg_trigger_depth() = 0) EXECUTE FUNCTION refuse_change();
CREATE TRIGGER append_only BEFORE UPDATE OR DELETE ON posting
  FOR EACH ROW WHEN (pg_trigger_depth() = 0) EXECUTE FUNCTION refuse_change();
CREATE TRIGGER never_truncated BEFORE TRUNCATE ON ledger_transaction
  FOR EACH STATEMENT EXECUTE FUNCTION refuse_change();
CREATE TRIGGER never_truncated BEFORE TRUNCATE ON posting
  FOR EACH STATEMENT EXECUTE FUNCTION refuse_change();

ALTER TABLE ledger_transaction ENABLE ROW LEVEL SECURITY;
ALTER TABLE ledger_transaction FORCE ROW LEVEL SECURITY;
CREATE POLICY own_rows ON ledger_transaction USING (user_id = current_setting('app.user_id')::uuid);
ALTER TABLE posting ENABLE ROW LEVEL SECURITY;
ALTER TABLE posting FORCE ROW LEVEL SECURITY;
CREATE POLICY own_rows ON posting USING (user_id = current_setting('app.user_id')::uuid);
GRANT SELECT, INSERT ON ledger_transaction, posting TO app_api, app_worker;
