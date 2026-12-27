-- Days for which the official sources did not say the same. Neither is believed alone on them, even if the other
-- stops answering later. They belong to no one, so there is no row security.
CREATE TABLE disputed_rate (
  base text NOT NULL REFERENCES currency,
  quote text NOT NULL REFERENCES currency,
  day date NOT NULL CHECK (isfinite(day)),
  noted_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (base, quote, day)
);
GRANT SELECT, INSERT ON disputed_rate TO app_worker;
