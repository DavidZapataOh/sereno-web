-- pgbench's transaction: what the application does to a busy table, one update and one insert.
\set id random(1, 1000000)
\set account random(1, 10000)
BEGIN;
UPDATE drill.drill_load SET amount = amount + 1 WHERE id = :id;
INSERT INTO drill.drill_load (account, amount) VALUES (:account, 1);
END;
