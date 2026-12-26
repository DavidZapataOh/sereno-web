CREATE TABLE account (id int PRIMARY KEY, country text);
INSERT INTO account SELECT id, NULL FROM generate_series(1, 2500) AS id;
