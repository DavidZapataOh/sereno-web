-- A constant default is stored in the catalog, so the column is added without rewriting the table.
ALTER TABLE drill.drill_load ADD COLUMN reviewed boolean NOT NULL DEFAULT false;
