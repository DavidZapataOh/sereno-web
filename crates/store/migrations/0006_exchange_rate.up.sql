-- Official exchange rates, one row for each day they are in force: a rate published for a weekend fills its days.
-- They belong to no one, so there is no row security. Written once: receipts already issued used these values.

-- What an official source answered, word for word: the proof of a rate.
CREATE TABLE rate_response (
  id uuid PRIMARY KEY DEFAULT uuidv7(),
  source text NOT NULL CHECK (source IN ('datos_abiertos', 'superfinanciera')),
  url text NOT NULL,
  body text NOT NULL,
  fetched_at timestamptz NOT NULL,
  UNIQUE (id, source)
);

CREATE TABLE exchange_rate (
  base text NOT NULL REFERENCES currency,
  quote text NOT NULL REFERENCES currency,
  day date NOT NULL CHECK (isfinite(day)),
  -- Units of quote for one of base, times 10^8.
  value_e8 bigint NOT NULL CHECK (value_e8 > 0),
  recorded_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (base, quote, day),
  CHECK (base <> quote)
);

-- Which sources gave that value, each once and with its answer, however long after the first.
CREATE TABLE exchange_rate_source (
  base text NOT NULL,
  quote text NOT NULL,
  day date NOT NULL,
  source text NOT NULL,
  response_id uuid NOT NULL,
  PRIMARY KEY (base, quote, day, source),
  FOREIGN KEY (base, quote, day) REFERENCES exchange_rate,
  FOREIGN KEY (response_id, source) REFERENCES rate_response (id, source)
);

CREATE TRIGGER never_changed BEFORE UPDATE OR DELETE ON rate_response
  FOR EACH ROW EXECUTE FUNCTION refuse_change();
CREATE TRIGGER never_changed BEFORE UPDATE OR DELETE ON exchange_rate
  FOR EACH ROW EXECUTE FUNCTION refuse_change();
CREATE TRIGGER never_changed BEFORE UPDATE OR DELETE ON exchange_rate_source
  FOR EACH ROW EXECUTE FUNCTION refuse_change();
CREATE TRIGGER never_truncated BEFORE TRUNCATE ON rate_response
  FOR EACH STATEMENT EXECUTE FUNCTION refuse_change();
CREATE TRIGGER never_truncated BEFORE TRUNCATE ON exchange_rate
  FOR EACH STATEMENT EXECUTE FUNCTION refuse_change();
CREATE TRIGGER never_truncated BEFORE TRUNCATE ON exchange_rate_source
  FOR EACH STATEMENT EXECUTE FUNCTION refuse_change();

GRANT SELECT ON rate_response, exchange_rate, exchange_rate_source TO app_api, app_worker;
GRANT INSERT ON rate_response, exchange_rate, exchange_rate_source TO app_worker;
