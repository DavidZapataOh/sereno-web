ALTER TABLE cost_counter ADD CONSTRAINT cost_counter_user_fk FOREIGN KEY (user_id) REFERENCES users (id);
