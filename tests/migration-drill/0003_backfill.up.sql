-- no-transaction
-- Committing every 5,000 rows keeps each batch's row locks short for the writes running meanwhile.
DO $$
DECLARE
  last_id bigint := 0;
  max_id bigint;
BEGIN
  SELECT coalesce(max(id), 0) INTO max_id FROM drill.drill_load;
  WHILE last_id < max_id LOOP
    UPDATE drill.drill_load SET reviewed = true WHERE id > last_id AND id <= last_id + 5000;
    last_id := last_id + 5000;
    COMMIT;
  END LOOP;
END
$$;
