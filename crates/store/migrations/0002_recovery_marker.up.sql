-- The API overwrites this single row every 30 seconds. In a restored copy, written_at tells how much was lost.
CREATE TABLE recovery_marker (
  id smallint PRIMARY KEY CHECK (id = 1),
  written_at timestamptz NOT NULL
);

-- On RDS the database bootstrap creates restore_validator as an IAM login user; elsewhere it only carries the grants.
DO $$
BEGIN
  IF NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'restore_validator') THEN
    CREATE ROLE restore_validator NOLOGIN;
  END IF;
END
$$;
-- ON CONFLICT (id) reads id, so the upsert needs SELECT on it.
GRANT SELECT (id), INSERT, UPDATE ON recovery_marker TO app_api;
GRANT SELECT ON recovery_marker, _sqlx_migrations TO restore_validator;
