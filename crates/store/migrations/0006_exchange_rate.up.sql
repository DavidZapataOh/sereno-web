-- Official exchange rates, one row for each day they are in force: a rate published for a weekend fills its days.
-- They belong to no one, so there is no row security. Written once: receipts already issued used these values.

-- What an official source answered, word for word: the proof of a rate.
CREATE TABLE rate_response (
  id uuid PRIMARY KEY DEFAULT uuidv7(),
  source text NOT NULL CHECK (source IN ('datos_abiertos', 'superfinanciera')),
  url text NOT NULL,
  body text NOT NULL,
  fetched_at timestamptz NOT NULL
);

CREATE TABLE exchange_rate (
  base text NOT NULL REFERENCES currency,
  quote text NOT NULL REFERENCES currency,
  day date NOT NULL CHECK (isfinite(day)),
  -- Units of quote for one of base, times 10^8.
  value_e8 bigint NOT NULL CHECK (value_e8 > 0),
  response_id uuid NOT NULL REFERENCES rate_response,
  -- The other source's answer, when it gave the same value.
  confirmation_id uuid REFERENCES rate_response,
  recorded_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (base, quote, day),
  CHECK (base <> quote),
  CHECK (confirmation_id <> response_id)
);

CREATE TRIGGER never_changed BEFORE UPDATE OR DELETE ON rate_response
  FOR EACH ROW EXECUTE FUNCTION refuse_change();
CREATE TRIGGER never_changed BEFORE UPDATE OR DELETE ON exchange_rate
  FOR EACH ROW EXECUTE FUNCTION refuse_change();
CREATE TRIGGER never_truncated BEFORE TRUNCATE ON rate_response
  FOR EACH STATEMENT EXECUTE FUNCTION refuse_change();
CREATE TRIGGER never_truncated BEFORE TRUNCATE ON exchange_rate
  FOR EACH STATEMENT EXECUTE FUNCTION refuse_change();

GRANT SELECT ON rate_response, exchange_rate TO app_api, app_worker;
GRANT INSERT ON rate_response, exchange_rate TO app_worker;
