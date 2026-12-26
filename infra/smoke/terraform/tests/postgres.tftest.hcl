mock_provider "aws" {}

# Never used here: every Temporal Cloud object is off, but the provider is configured anyway.
mock_provider "temporalcloud" {}

variables {
  staging_account_id = "111111111111"
  enable_host        = true
  enable_postgres    = true
}

run "rds_engine_major_is_18" {
  assert {
    condition     = aws_db_instance.smoke[0].engine == "postgres" && startswith(aws_db_instance.smoke[0].engine_version, "18")
    error_message = "The database must run PostgreSQL 18."
  }
}

run "launch_class_single_az" {
  assert {
    condition     = aws_db_instance.smoke[0].instance_class == "db.t4g.micro" && !aws_db_instance.smoke[0].multi_az
    error_message = "The database must be a single-AZ db.t4g.micro, the launch shape."
  }
}

run "pitr_enabled" {
  assert {
    condition     = aws_db_instance.smoke[0].backup_retention_period >= 1
    error_message = "Automated backups must be on: point-in-time recovery needs a retention of at least one day."
  }
}

run "partman_maintenance_scheduler_loaded" {
  assert {
    condition     = strcontains(local.db_params["shared_preload_libraries"], "pg_cron") && local.db_params["cron.database_name"] == "smoke"
    error_message = "pg_cron must be preloaded and run in database smoke, so pg_partman maintenance runs without a manual call."
  }
}

run "force_ssl_on" {
  assert {
    condition     = local.db_params["rds.force_ssl"] == "1"
    error_message = "rds.force_ssl must be 1: the server must refuse connections without TLS."
  }
}

run "iam_auth_encryption_private" {
  assert {
    condition     = aws_db_instance.smoke[0].iam_database_authentication_enabled && aws_db_instance.smoke[0].storage_encrypted && !aws_db_instance.smoke[0].publicly_accessible
    error_message = "The database must accept IAM authentication, encrypt its storage and have no public address."
  }
}
