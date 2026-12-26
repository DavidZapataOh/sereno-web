-- restore_validator stays: the infrastructure may rely on it.
REVOKE SELECT ON _sqlx_migrations FROM restore_validator;
DROP TABLE recovery_marker;
