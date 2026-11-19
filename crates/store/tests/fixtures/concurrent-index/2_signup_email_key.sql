-- no-transaction
CREATE UNIQUE INDEX CONCURRENTLY signup_email_key ON signup (email);
