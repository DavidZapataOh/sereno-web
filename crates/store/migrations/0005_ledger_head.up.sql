-- The end of each person's ledger, kept beside it: without this, losing the last transactions would leave no trace.
ALTER TABLE person
  ADD COLUMN ledger_sequence bigint NOT NULL DEFAULT 0,
  ADD COLUMN ledger_hash bytea;

-- Row security applies to migrator too, and it has no app.user_id.
ALTER TABLE person NO FORCE ROW LEVEL SECURITY;
ALTER TABLE ledger_transaction NO FORCE ROW LEVEL SECURITY;
UPDATE person p SET ledger_sequence = t.sequence, ledger_hash = t.hash
FROM (SELECT DISTINCT ON (user_id) user_id, sequence, hash FROM ledger_transaction ORDER BY user_id, sequence DESC) t
WHERE t.user_id = p.user_id;
ALTER TABLE person FORCE ROW LEVEL SECURITY;
ALTER TABLE ledger_transaction FORCE ROW LEVEL SECURITY;

-- Runs as the tables' owner, so the application moves the end only by posting. Without EXECUTE it cannot put this
-- function on a table of its own either.
CREATE FUNCTION advance_ledger() RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER SET search_path = '' AS $$
BEGIN
  UPDATE public.person SET ledger_sequence = NEW.sequence, ledger_hash = NEW.hash
  WHERE user_id = NEW.user_id AND ledger_sequence = NEW.sequence - 1;
  IF NOT FOUND THEN
    RAISE EXCEPTION 'the transaction breaks the ledger'
      USING ERRCODE = 'check_violation', CONSTRAINT = 'ledger_transaction_follows_the_last';
  END IF;
  RETURN NULL;
END
$$;
REVOKE EXECUTE ON FUNCTION advance_ledger FROM PUBLIC;
CREATE TRIGGER advance_ledger AFTER INSERT ON ledger_transaction
  FOR EACH ROW EXECUTE FUNCTION advance_ledger();

-- Nor can it add a person whose ledger has an end already.
REVOKE INSERT ON person FROM app_api, app_worker;
GRANT INSERT (user_id, country, locale, time_zone, document_type, document_number_hmac, nit_last_two, sealed)
  ON person TO app_api, app_worker;
