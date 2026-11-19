-- no-transaction
DO $$
BEGIN
  LOOP
    UPDATE account SET country = 'CO'
    WHERE id IN (SELECT id FROM account WHERE country IS NULL LIMIT 1000);
    EXIT WHEN NOT FOUND;
    COMMIT;
  END LOOP;
END
$$;
