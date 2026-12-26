-- Verifies the PostgreSQL 18 features the launch schema relies on. Run with psql against database "smoke"
-- as the master user; exits non-zero on the first failed check. Safe to re-run.
\set ON_ERROR_STOP on
\pset pager off

DO $$
BEGIN
  IF current_setting('server_version_num')::int / 10000 <> 18 THEN
    RAISE EXCEPTION 'server_version_major_is_18 failed: server is %', current_setting('server_version');
  END IF;
END
$$;

DO $$
BEGIN
  BEGIN
    CREATE EXTENSION IF NOT EXISTS vector;
    CREATE SCHEMA IF NOT EXISTS partman;
    CREATE EXTENSION IF NOT EXISTS pg_partman SCHEMA partman;
    CREATE EXTENSION IF NOT EXISTS pgcrypto;
    CREATE EXTENSION IF NOT EXISTS btree_gist;
  EXCEPTION WHEN OTHERS THEN
    RAISE EXCEPTION 'extensions_installed failed: %', SQLERRM;
  END;

  IF (SELECT string_to_array(extversion, '.')::int[] FROM pg_extension WHERE extname = 'vector') < '{0,8,0}' THEN
    RAISE EXCEPTION 'extensions_installed failed: vector % is older than 0.8.0',
      (SELECT extversion FROM pg_extension WHERE extname = 'vector');
  END IF;
  IF (SELECT string_to_array(extversion, '.')::int[] FROM pg_extension WHERE extname = 'pg_partman') < '{5,2}' THEN
    RAISE EXCEPTION 'extensions_installed failed: pg_partman % is older than 5.2',
      (SELECT extversion FROM pg_extension WHERE extname = 'pg_partman');
  END IF;
END
$$;

SELECT extname, extversion
FROM pg_extension
WHERE extname IN ('vector', 'pg_partman', 'pgcrypto', 'btree_gist')
ORDER BY extname;

CREATE EXTENSION IF NOT EXISTS pg_cron;

-- Fixtures of earlier runs: partman and pg_cron keep their configuration outside the schema they manage.
SELECT cron.unschedule(jobid) FROM cron.job WHERE jobname = 'smoke-partman';
DELETE FROM partman.part_config WHERE parent_table = 'smoke.events';
DROP TABLE IF EXISTS partman.template_smoke_events;
DROP SCHEMA IF EXISTS smoke CASCADE;
DROP ROLE IF EXISTS smoke_tenant;
CREATE SCHEMA smoke;
CREATE ROLE smoke_tenant NOLOGIN NOBYPASSRLS;
-- Since PostgreSQL 16 a role's creator may administer it but not switch to it without this grant.
GRANT smoke_tenant TO CURRENT_USER;

DO $$
DECLARE
  a uuid := uuidv7();
  b uuid := uuidv7();
BEGIN
  IF uuid_extract_version(a) <> 7 OR uuid_extract_version(b) <> 7 THEN
    RAISE EXCEPTION 'uuidv7_is_version_7_and_ordered failed: versions % and %',
      uuid_extract_version(a), uuid_extract_version(b);
  END IF;
  IF NOT a < b THEN
    RAISE EXCEPTION 'uuidv7_is_version_7_and_ordered failed: % is not before %', a, b;
  END IF;
END
$$;

DO $$
BEGIN
  CREATE TABLE smoke.prices (
    id int,
    valid_during tstzrange,
    PRIMARY KEY (id, valid_during WITHOUT OVERLAPS)
  );
  INSERT INTO smoke.prices VALUES (1, tstzrange('2026-01-01', '2026-02-01'));
  BEGIN
    INSERT INTO smoke.prices VALUES (1, tstzrange('2026-01-15', '2026-03-01'));
  EXCEPTION WHEN SQLSTATE '23P01' THEN
    RETURN;
  END;
  RAISE EXCEPTION 'without_overlaps_rejects_overlap failed: an overlapping period was accepted';
END
$$;

DO $$
BEGIN
  CREATE TABLE smoke.contracts (
    id int,
    valid_during tstzrange,
    PRIMARY KEY (id, valid_during WITHOUT OVERLAPS)
  );
  CREATE TABLE smoke.contract_terms (
    id int,
    contract_id int,
    valid_during tstzrange,
    PRIMARY KEY (id, valid_during WITHOUT OVERLAPS),
    FOREIGN KEY (contract_id, PERIOD valid_during) REFERENCES smoke.contracts (id, PERIOD valid_during)
  );
  INSERT INTO smoke.contracts VALUES (1, tstzrange('2026-01-01', '2026-02-01'));
  INSERT INTO smoke.contract_terms VALUES (1, 1, tstzrange('2026-01-05', '2026-01-20'));
  BEGIN
    INSERT INTO smoke.contract_terms VALUES (2, 1, tstzrange('2026-01-15', '2026-03-01'));
  EXCEPTION WHEN SQLSTATE '23503' THEN
    RETURN;
  END;
  RAISE EXCEPTION 'period_foreign_key_rejects_uncovered_child failed: a child outside its parent''s period was accepted';
END
$$;

DO $$
DECLARE
  user_a constant uuid := '019a0000-0000-7000-8000-00000000000a';
  user_b constant uuid := '019a0000-0000-7000-8000-00000000000b';
  visible_b int;
  visible_a int;
BEGIN
  CREATE TABLE smoke.movements (owner uuid NOT NULL, amount numeric NOT NULL);
  ALTER TABLE smoke.movements ENABLE ROW LEVEL SECURITY;
  ALTER TABLE smoke.movements FORCE ROW LEVEL SECURITY;
  CREATE POLICY owner_only ON smoke.movements USING (owner = current_setting('app.user_id')::uuid);
  GRANT USAGE ON SCHEMA smoke TO smoke_tenant;
  GRANT SELECT, INSERT ON smoke.movements TO smoke_tenant;

  -- FORCE applies the policy to the table owner too, so each seed row is written under its own user.
  PERFORM set_config('app.user_id', user_a::text, true);
  INSERT INTO smoke.movements VALUES (user_a, 10);
  PERFORM set_config('app.user_id', user_b::text, true);
  INSERT INTO smoke.movements VALUES (user_b, 20);

  IF (SELECT rolbypassrls FROM pg_roles WHERE rolname = 'smoke_tenant') THEN
    RAISE EXCEPTION 'forced_rls_hides_other_tenant_rows failed: smoke_tenant has BYPASSRLS';
  END IF;

  SET LOCAL ROLE smoke_tenant;
  PERFORM set_config('app.user_id', user_a::text, true);
  SELECT count(*) FILTER (WHERE owner = user_b), count(*) FILTER (WHERE owner = user_a)
    INTO visible_b, visible_a
    FROM smoke.movements;
  IF visible_b <> 0 OR visible_a <> 1 THEN
    RAISE EXCEPTION 'forced_rls_hides_other_tenant_rows failed: user A sees % own and % foreign rows', visible_a, visible_b;
  END IF;

  BEGIN
    INSERT INTO smoke.movements VALUES (user_b, 30);
  EXCEPTION WHEN SQLSTATE '42501' THEN
    RETURN;
  END;
  RAISE EXCEPTION 'forced_rls_hides_other_tenant_rows failed: user A inserted a row owned by user B';
END
$$;

DO $$
BEGIN
  IF encode(digest('abc', 'sha256'), 'hex') <> 'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad' THEN
    RAISE EXCEPTION 'pgcrypto_sha256_vector failed: digest is %', encode(digest('abc', 'sha256'), 'hex');
  END IF;
END
$$;

DO $$
DECLARE
  nearest int;
  plan text := '';
  line text;
BEGIN
  CREATE TABLE smoke.items (id int PRIMARY KEY, embedding vector(3) NOT NULL);
  CREATE INDEX items_embedding ON smoke.items USING hnsw (embedding vector_l2_ops);
  INSERT INTO smoke.items VALUES (1, '[1,0,0]'), (2, '[0,1,0]'), (3, '[0,0,1]');
  -- Three rows would be read sequentially; the check must go through the HNSW index.
  SET LOCAL enable_seqscan = off;
  FOR line IN EXECUTE 'EXPLAIN (COSTS OFF) SELECT id FROM smoke.items ORDER BY embedding <-> ''[1,0,0]'' LIMIT 1' LOOP
    plan := plan || line || E'\n';
  END LOOP;
  IF position('items_embedding' IN plan) = 0 THEN
    RAISE EXCEPTION 'pgvector_hnsw_nearest_neighbor failed: the query did not use the HNSW index: %', plan;
  END IF;
  SELECT id INTO nearest FROM smoke.items ORDER BY embedding <-> '[1,0,0]' LIMIT 1;
  IF nearest IS DISTINCT FROM 1 THEN
    RAISE EXCEPTION 'pgvector_hnsw_nearest_neighbor failed: nearest row is %', nearest;
  END IF;
END
$$;

-- On RDS, pg_partman maintenance runs from pg_cron (preloaded, cron.database_name = smoke), not pg_partman_bgw.
-- https://docs.aws.amazon.com/AmazonRDS/latest/UserGuide/PostgreSQL_Partitions.html
-- The scheduled job sees only committed configuration: these run as their own autocommitted statements.
CREATE TABLE smoke.events (
  id bigint GENERATED ALWAYS AS IDENTITY,
  created_at timestamptz NOT NULL DEFAULT now()
) PARTITION BY RANGE (created_at);
SELECT partman.create_parent(
  p_parent_table => 'smoke.events',
  p_control => 'created_at',
  p_interval => '1 day',
  p_premake => 2
);
-- With infinite_time_partitions off (the default), maintenance premakes only ahead of existing data.
INSERT INTO smoke.events DEFAULT VALUES;
SELECT set_config('smoke.partitions_before', count(*)::text, false)
FROM pg_inherits
WHERE inhparent = 'smoke.events'::regclass;
UPDATE partman.part_config SET premake = 4 WHERE parent_table = 'smoke.events';
SELECT cron.schedule('smoke-partman', '* * * * *', 'CALL partman.run_maintenance_proc()');
-- The job runs once a minute; 75 s always spans one run after the commit above.
SELECT pg_sleep(75);

DO $$
DECLARE
  before int := current_setting('smoke.partitions_before')::int;
  after int;
BEGIN
  SELECT count(*) INTO after FROM pg_inherits WHERE inhparent = 'smoke.events'::regclass;
  IF after <> before + 2 THEN
    RAISE EXCEPTION 'partman_scheduled_maintenance_premakes failed: % partitions before, % after', before, after;
  END IF;
END
$$;

SELECT cron.unschedule('smoke-partman');

\echo SMOKE OK
