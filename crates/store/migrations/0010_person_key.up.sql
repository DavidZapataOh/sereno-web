-- The key behind the *_hmac columns of a person's rows, encrypted with their own. It never changes: with another one, every source
-- would look new and be posted again.
CREATE TABLE person_key (
  user_id uuid PRIMARY KEY REFERENCES person ON DELETE CASCADE,
  -- The key alone is 32 bytes: that long or less, it is not encrypted.
  sealed bytea NOT NULL CHECK (octet_length(sealed) > 32),
  created_at timestamptz NOT NULL DEFAULT now()
);
ALTER TABLE person_key ENABLE ROW LEVEL SECURITY;
ALTER TABLE person_key FORCE ROW LEVEL SECURITY;
CREATE POLICY own_rows ON person_key USING (user_id = current_setting('app.user_id')::uuid);
GRANT SELECT, INSERT ON person_key TO app_api, app_worker;
