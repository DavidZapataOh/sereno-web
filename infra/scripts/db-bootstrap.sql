-- What migrations cannot do as migrator, which is neither superuser nor able to create roles: install the
-- extensions that need rds_superuser and create the IAM login users. Run as the master user by db-bootstrap.sh
-- before anything migrates; running it again changes nothing. A new untrusted extension or database user is added here.

CREATE SCHEMA IF NOT EXISTS partman;
CREATE EXTENSION IF NOT EXISTS pg_partman SCHEMA partman;
-- pg_cron is preloaded and can only be created in cron.database_name, the application database.
CREATE EXTENSION IF NOT EXISTS pg_cron;

-- An earlier migration may have created app_api and app_worker NOLOGIN, so existing roles are altered too.
DO $$
DECLARE
  role_name text;
BEGIN
  FOREACH role_name IN ARRAY ARRAY['app_api', 'app_worker', 'erasure', 'migrator', 'restore_validator'] LOOP
    IF EXISTS (SELECT FROM pg_roles WHERE rolname = role_name) THEN
      EXECUTE format('ALTER ROLE %I LOGIN', role_name);
    ELSE
      EXECUTE format('CREATE ROLE %I LOGIN', role_name);
    END IF;
    -- rds_iam exists only on RDS: there they sign in with IAM tokens and never with a password.
    IF EXISTS (SELECT FROM pg_roles WHERE rolname = 'rds_iam') THEN
      EXECUTE format('GRANT rds_iam TO %I', role_name);
    END IF;
  END LOOP;
END
$$;

-- migrator owns the schema's tables, and through them grants the other users what they need. Creating a schema,
-- even with IF NOT EXISTS, takes CREATE on the database.
DO $$
BEGIN
  EXECUTE format('GRANT CREATE ON DATABASE %I TO migrator', current_database());
END
$$;
GRANT CREATE ON SCHEMA public TO migrator;
-- pg_partman as a non-superuser: https://github.com/pgpartman/pg_partman#installation
GRANT ALL ON SCHEMA partman TO migrator;
GRANT ALL ON ALL TABLES IN SCHEMA partman TO migrator;
GRANT EXECUTE ON ALL FUNCTIONS IN SCHEMA partman TO migrator;
GRANT EXECUTE ON ALL PROCEDURES IN SCHEMA partman TO migrator;
-- Jobs run as the user who schedules them:
-- https://docs.aws.amazon.com/AmazonRDS/latest/UserGuide/PostgreSQL_pg_cron.html
GRANT USAGE ON SCHEMA cron TO migrator;
-- To tell autovacuum from an index build when it drops a failed build's leftover (store::migrate). It reads every
-- session's activity, no more than migrator, which owns every table, could read already.
GRANT pg_read_all_stats TO migrator;
