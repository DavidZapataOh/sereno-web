-- Each reading of a source that was put in force, by a better extractor each time: the last one is what the ledger
-- says. A source is known by source_hmac, which reveals nothing without the person's key.
CREATE TABLE source_reading (
  user_id uuid NOT NULL REFERENCES person ON DELETE CASCADE,
  source_hmac bytea NOT NULL CHECK (octet_length(source_hmac) = 32),
  number bigint NOT NULL CHECK (number > 0),
  source text NOT NULL CHECK (source IN ('document', 'email', 'whatsapp', 'manual')),
  document_id uuid,
  sealed_id bytea,
  extractor_kind text NOT NULL CHECK (extractor_kind IN ('model', 'parser', 'person')),
  extractor text NOT NULL CHECK (extractor ~ '^[a-z0-9_.-]+$'),
  extractor_version bigint NOT NULL CHECK (extractor_version BETWEEN 1 AND 4294967295),
  created_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (user_id, source_hmac, number),
  FOREIGN KEY (user_id, document_id) REFERENCES document,
  CHECK ((source = 'document') = (document_id IS NOT NULL)),
  CHECK ((source IN ('email', 'whatsapp')) = (sealed_id IS NOT NULL))
);

-- The reading that posted each transaction and where in the source its fact was. For the reversal of what a later
-- reading no longer found, that reading and the original's place; a reversal without a row is the person's.
CREATE TABLE origin (
  user_id uuid NOT NULL REFERENCES person ON DELETE CASCADE,
  sequence bigint NOT NULL,
  source_hmac bytea NOT NULL,
  reading bigint NOT NULL,
  page bigint CHECK (page BETWEEN 1 AND 65535),
  line bigint NOT NULL CHECK (line BETWEEN 1 AND 4294967295),
  content_hmac bytea NOT NULL CHECK (octet_length(content_hmac) = 32),
  PRIMARY KEY (user_id, sequence),
  FOREIGN KEY (user_id, sequence) REFERENCES ledger_transaction,
  FOREIGN KEY (user_id, source_hmac, reading) REFERENCES source_reading
);
CREATE INDEX origin_source_idx ON origin (user_id, source_hmac);

DO $$
DECLARE
  user_table text;
BEGIN
  FOREACH user_table IN ARRAY ARRAY['source_reading', 'origin'] LOOP
    EXECUTE format('CREATE TRIGGER never_updated BEFORE UPDATE ON %I FOR EACH ROW EXECUTE FUNCTION refuse_change()', user_table);
    EXECUTE format('CREATE TRIGGER never_deleted BEFORE DELETE ON %I FOR EACH ROW WHEN (pg_trigger_depth() = 0) EXECUTE FUNCTION refuse_change()', user_table);
    EXECUTE format('CREATE TRIGGER never_truncated BEFORE TRUNCATE ON %I FOR EACH STATEMENT EXECUTE FUNCTION refuse_change()', user_table);
    EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', user_table);
    EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', user_table);
    EXECUTE format('CREATE POLICY own_rows ON %I USING (user_id = current_setting(''app.user_id'')::uuid)', user_table);
    EXECUTE format('GRANT SELECT, INSERT ON %I TO app_api, app_worker', user_table);
  END LOOP;
END
$$;
