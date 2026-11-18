-- Per-user daily spend on paid services, written only by cost-guard. Holds ids and counters, no amounts
-- tied to a person's finances, so it has no row-level security.
CREATE TABLE cost_counter (
  user_id uuid,
  kind text,
  day date,
  units bigint NOT NULL CHECK (units >= 0),
  PRIMARY KEY (user_id, kind, day)
) PARTITION BY RANGE (day);

CREATE SCHEMA IF NOT EXISTS partman;
CREATE EXTENSION IF NOT EXISTS pg_partman SCHEMA partman;
-- pg_cron is preloaded and can only be created in cron.database_name, the application database.
CREATE EXTENSION IF NOT EXISTS pg_cron;

SELECT partman.create_parent(
  p_parent_table => 'public.cost_counter',
  p_control => 'day',
  p_interval => '1 day',
  p_premake => 3
);
-- Partitions keep coming on days without writes, so a quiet day never lands in the default partition.
UPDATE partman.part_config
SET retention = '7 days', retention_keep_table = false, infinite_time_partitions = true
WHERE parent_table = 'public.cost_counter';

-- RDS does not allow pg_partman_bgw; pg_cron runs the maintenance instead.
SELECT cron.schedule('partman-maintenance', '@hourly', 'CALL partman.run_maintenance_proc()');

-- On RDS the infrastructure creates these as IAM login users; elsewhere they only carry the grants.
DO $$
BEGIN
  IF NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'app_api') THEN
    CREATE ROLE app_api NOLOGIN;
  END IF;
  IF NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'app_worker') THEN
    CREATE ROLE app_worker NOLOGIN;
  END IF;
END
$$;
GRANT SELECT, INSERT, UPDATE ON cost_counter TO app_api, app_worker;
