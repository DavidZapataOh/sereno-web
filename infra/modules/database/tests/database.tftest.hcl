mock_provider "aws" {}

variables {
  env               = "staging"
  stack             = "staging"
  subnet_ids        = ["subnet-0a1b2c3d4e5f60001", "subnet-0a1b2c3d4e5f60002"]
  security_group_id = "sg-0a1b2c3d4e5f60002"
  az                = "us-east-1a"
  kms_key_arn       = "arn:aws:kms:us-east-1:111111111111:key/0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0"
}

run "prod_is_encrypted_protected_with_pitr" {
  command = plan

  variables {
    env   = "prod"
    stack = "prod"
  }

  assert {
    condition     = aws_db_instance.this.storage_encrypted && aws_db_instance.this.kms_key_id == var.kms_key_arn
    error_message = "Storage must be encrypted with the db key."
  }

  assert {
    condition     = aws_db_instance.this.deletion_protection && aws_db_instance.this.backup_retention_period == 7 && aws_db_instance.this.copy_tags_to_snapshot
    error_message = "Prod must have deletion protection, 7 days of PITR and tags copied to snapshots."
  }

  assert {
    condition     = !aws_db_instance.this.skip_final_snapshot && aws_db_instance.this.final_snapshot_identifier == "sereno-prod-final" && !aws_db_instance.this.delete_automated_backups
    error_message = "Prod must take a final snapshot and keep its automated backups on delete."
  }
}

run "launch_shape_single_az" {
  command = plan

  variables {
    env   = "prod"
    stack = "prod"
  }

  assert {
    condition     = aws_db_instance.this.instance_class == "db.t4g.small" && !aws_db_instance.this.multi_az && aws_db_instance.this.availability_zone == var.az
    error_message = "The launch shape is a single-AZ db.t4g.small in the host's zone."
  }

  assert {
    condition     = aws_db_instance.this.storage_type == "gp3" && aws_db_instance.this.allocated_storage == 20 && aws_db_instance.this.max_allocated_storage == 100
    error_message = "Storage must be 20 GB of gp3 that grows up to 100 GB."
  }
}

run "staging_is_disposable" {
  command = plan

  assert {
    condition     = !aws_db_instance.this.deletion_protection && aws_db_instance.this.skip_final_snapshot && aws_db_instance.this.delete_automated_backups && aws_db_instance.this.backup_retention_period == 1
    error_message = "Staging must be deletable without a final snapshot and keep 1 day of backups."
  }

  assert {
    condition     = aws_db_instance.this.storage_encrypted && aws_db_instance.this.kms_key_id == var.kms_key_arn
    error_message = "Staging must still be encrypted with the db key."
  }
}

run "iam_auth_and_managed_master_password" {
  command = plan

  assert {
    condition     = aws_db_instance.this.iam_database_authentication_enabled && aws_db_instance.this.manage_master_user_password
    error_message = "IAM authentication must be on and RDS must manage the master password."
  }

  assert {
    condition     = aws_db_instance.this.engine == "postgres" && aws_db_instance.this.engine_version == "18" && aws_db_instance.this.auto_minor_version_upgrade
    error_message = "The engine must be PostgreSQL pinned to major 18 with automatic minor upgrades."
  }

  assert {
    condition     = aws_db_instance.this.db_name == "sereno" && aws_db_instance.this.identifier == "sereno-staging"
    error_message = "The database must be named sereno and the instance sereno-<stack>."
  }

  assert {
    condition     = output.iam_db_user_api == "app_api" && output.iam_db_user_worker == "app_worker" && output.iam_db_user_migrator == "migrator"
    error_message = "The IAM database users must be app_api, app_worker and migrator."
  }
}

run "parameters" {
  command = plan

  assert {
    condition     = aws_db_parameter_group.this.family == "postgres18" && aws_db_instance.this.parameter_group_name == aws_db_parameter_group.this.name
    error_message = "The instance must use a postgres18 parameter group of its own."
  }

  assert {
    condition = { for p in aws_db_parameter_group.this.parameter : p.name => p.value } == {
      "shared_preload_libraries"   = "pg_cron,pg_stat_statements"
      "cron.database_name"         = "sereno"
      "rds.force_ssl"              = "1"
      "log_min_duration_statement" = "500"
      "log_parameter_max_length"   = "0"
    }
    error_message = "The parameter group must preload pg_cron and pg_stat_statements, run cron in sereno, force TLS, log slow statements and omit bind values."
  }

  assert {
    condition = { for p in aws_db_parameter_group.this.parameter : p.name => p.apply_method } == {
      "shared_preload_libraries"   = "pending-reboot"
      "cron.database_name"         = "pending-reboot"
      "rds.force_ssl"              = "pending-reboot"
      "log_min_duration_statement" = "immediate"
      "log_parameter_max_length"   = "immediate"
    }
    error_message = "Static parameters and rds.force_ssl (stored by RDS as pending-reboot at its default) must apply on reboot, the other dynamic ones immediately."
  }
}

run "private_only" {
  command = plan

  assert {
    condition     = !aws_db_instance.this.publicly_accessible && aws_db_instance.this.vpc_security_group_ids == toset([var.security_group_id])
    error_message = "The database must have no public address and only the database security group."
  }

  assert {
    condition     = aws_db_subnet_group.this.subnet_ids == toset(var.subnet_ids) && aws_db_instance.this.db_subnet_group_name == aws_db_subnet_group.this.name && output.subnet_group_name == aws_db_subnet_group.this.name
    error_message = "The database must live in the given private subnets, whose group restored copies join."
  }
}

run "logs_exported_to_groups_with_retention" {
  command = plan

  assert {
    condition     = aws_db_instance.this.enabled_cloudwatch_logs_exports == toset(["postgresql", "iam-db-auth-error"])
    error_message = "The instance must export the postgresql and iam-db-auth-error logs."
  }

  assert {
    condition = sort([for g in aws_cloudwatch_log_group.this : g.name]) == tolist([
      "/aws/rds/instance/sereno-staging/iam-db-auth-error",
      "/aws/rds/instance/sereno-staging/postgresql",
    ])
    error_message = "Terraform must own the log groups RDS writes to, so they go away with the stack."
  }

  assert {
    condition     = alltrue([for g in aws_cloudwatch_log_group.this : g.retention_in_days == 30])
    error_message = "The log groups must keep 30 days."
  }
}

run "performance_insights_free_tier" {
  command = plan

  assert {
    condition     = aws_db_instance.this.performance_insights_enabled && aws_db_instance.this.performance_insights_retention_period == 7 && aws_db_instance.this.performance_insights_kms_key_id == var.kms_key_arn
    error_message = "Performance Insights must keep the free 7 days, encrypted with the db key."
  }
}

run "new_instance_by_default" {
  command = plan

  assert {
    condition     = output.restored_from == null
    error_message = "Without a recovery point the instance starts empty."
  }

  assert {
    condition     = output.kms_key_arn == var.kms_key_arn
    error_message = "The module must report the key that encrypts the instance."
  }
}

run "restores_from_a_recovery_point" {
  command = plan

  variables {
    az                          = "us-east-2a"
    kms_key_arn                 = "arn:aws:kms:us-east-2:111111111111:key/mrk-0123456789abcdef0123456789abcdef"
    restore_from_recovery_point = "arn:aws:rds:us-east-2:111111111111:snapshot:awsbackup:copyjob-0a1b2c3d-4e5f-6789-abcd-ef0123456789"
  }

  assert {
    condition     = aws_db_instance.this.snapshot_identifier == var.restore_from_recovery_point && output.restored_from == var.restore_from_recovery_point
    error_message = "The instance must be restored from the recovery point AWS Backup keeps as an RDS snapshot."
  }

  # RDS restores a snapshot with the snapshot's key, so a different key here would replace the instance.
  assert {
    condition     = aws_db_instance.this.kms_key_id == var.kms_key_arn && aws_db_instance.this.storage_encrypted
    error_message = "The restored instance stays encrypted with the db key of its region."
  }

  assert {
    condition     = aws_db_instance.this.iam_database_authentication_enabled && aws_db_instance.this.manage_master_user_password
    error_message = "The restored instance keeps IAM authentication and a master password RDS manages."
  }
}

# A restored instance stays when the stack is applied again with a later copy (or none): RDS would replace it.
run "restored_instance_applied" {
  override_resource {
    target = aws_db_instance.this
    values = {
      master_user_secret = [{ secret_arn = "arn:aws:secretsmanager:us-east-2:111111111111:secret:rds!db-0a1b2c3d-AbCdEf" }]
    }
  }

  variables {
    az                          = "us-east-2a"
    kms_key_arn                 = "arn:aws:kms:us-east-2:111111111111:key/mrk-0123456789abcdef0123456789abcdef"
    restore_from_recovery_point = "arn:aws:rds:us-east-2:111111111111:snapshot:awsbackup:copyjob-0a1b2c3d-4e5f-6789-abcd-ef0123456789"
  }

  assert {
    condition     = output.restored_from == "arn:aws:rds:us-east-2:111111111111:snapshot:awsbackup:copyjob-0a1b2c3d-4e5f-6789-abcd-ef0123456789"
    error_message = "The applied instance records the recovery point it was restored from."
  }
}

run "reapply_with_another_point_keeps_the_restored_instance" {
  command = plan

  variables {
    az                          = "us-east-2a"
    kms_key_arn                 = "arn:aws:kms:us-east-2:111111111111:key/mrk-0123456789abcdef0123456789abcdef"
    restore_from_recovery_point = "arn:aws:rds:us-east-2:111111111111:snapshot:awsbackup:copyjob-ffffffff-4e5f-6789-abcd-ef0123456789"
  }

  assert {
    condition     = aws_db_instance.this.snapshot_identifier == run.restored_instance_applied.restored_from && output.restored_from == run.restored_instance_applied.restored_from
    error_message = "A later recovery point must not replace the restored database: snapshot_identifier only counts at creation."
  }
}

run "rejects_a_recovery_point_that_is_no_snapshot" {
  command = plan

  variables {
    restore_from_recovery_point = "arn:aws:backup:us-east-2:111111111111:recovery-point:continuous:db-abcdefghijklmnopqrstuvwxyz-0a1b2c3d"
  }

  expect_failures = [var.restore_from_recovery_point]
}
