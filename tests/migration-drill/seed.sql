-- The drill's table, in its own schema so nothing of the application's is touched: a million rows, as a busy
-- table would hold, for the migrations to change while pgbench writes to it. Starts over each time.
DROP SCHEMA IF EXISTS drill CASCADE;
CREATE SCHEMA drill;
CREATE TABLE drill.drill_load (
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  account bigint NOT NULL,
  amount numeric(14, 2) NOT NULL,
  created_at timestamptz NOT NULL DEFAULT now()
);
INSERT INTO drill.drill_load (account, amount)
SELECT 1 + (n % 10000), (n % 100000) / 100.0
FROM generate_series(1, 1000000) AS n;
ANALYZE drill.drill_load;
