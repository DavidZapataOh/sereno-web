locals {
  identifier = "sereno-${var.stack}"
  prod       = var.env == "prod"
  db_name    = "sereno"
  log_types  = ["postgresql", "iam-db-auth-error"]
}

resource "aws_db_subnet_group" "this" {
  name       = local.identifier
  subnet_ids = var.subnet_ids

  tags = {
    Name      = local.identifier
    component = "database"
  }
}

resource "aws_db_parameter_group" "this" {
  name   = "${local.identifier}-postgres18"
  family = "postgres18"

  # pg_partman maintenance runs from pg_cron: RDS does not allow pg_partman_bgw.
  # https://docs.aws.amazon.com/AmazonRDS/latest/UserGuide/PostgreSQL_Partitions.html
  # Static parameters: RDS rejects apply_method "immediate" for them.
  parameter {
    name         = "shared_preload_libraries"
    value        = "pg_cron,pg_stat_statements"
    apply_method = "pending-reboot"
  }

  parameter {
    name         = "cron.database_name"
    value        = local.db_name
    apply_method = "pending-reboot"
  }

  # Dynamic, but at its default value RDS stores it as pending-reboot; "immediate" would show as drift on every plan.
  parameter {
    name         = "rds.force_ssl"
    value        = "1"
    apply_method = "pending-reboot"
  }

  parameter {
    name         = "log_min_duration_statement"
    value        = "500"
    apply_method = "immediate"
  }

  # Keeps bind values (user data) out of slow-statement logs.
  parameter {
    name         = "log_parameter_max_length"
    value        = "0"
    apply_method = "immediate"
  }

  tags = {
    Name      = "${local.identifier}-postgres18"
    component = "database"
  }
}

# Created before the instance so RDS exports into groups Terraform owns: with a retention, and gone on destroy.
# https://docs.aws.amazon.com/AmazonRDS/latest/UserGuide/USER_LogAccess.Procedural.UploadtoCloudWatch.html
resource "aws_cloudwatch_log_group" "this" {
  #checkov:skip=CKV_AWS_158:CloudWatch Logs default encryption, no KMS key (ADR 0006)
  #checkov:skip=CKV_AWS_338:30 days covers incident review; bind values are not logged
  for_each = toset(local.log_types)

  name              = "/aws/rds/instance/${local.identifier}/${each.key}"
  retention_in_days = 30

  tags = {
    component = "database"
  }
}

resource "aws_db_instance" "this" {
  #checkov:skip=CKV_AWS_157:Single-AZ at launch; Multi-AZ at 360 paying users or before 2027-07-01 (ADR 0003)
  #checkov:skip=CKV_AWS_118:Enhanced Monitoring bills CloudWatch Logs ingestion; Performance Insights covers it
  identifier     = local.identifier
  engine         = "postgres"
  engine_version = var.engine_version
  instance_class = var.instance_class
  db_name        = local.db_name
  username       = "sereno_admin"

  # AWS Backup keeps an RDS recovery point as a DB snapshot; a restore brings its data, users and roles, and
  # RDS keeps the snapshot's key, which must be kms_key_arn.
  snapshot_identifier = var.restore_from_recovery_point

  manage_master_user_password         = true
  iam_database_authentication_enabled = true

  multi_az               = var.multi_az
  availability_zone      = var.multi_az ? null : var.az
  db_subnet_group_name   = aws_db_subnet_group.this.name
  vpc_security_group_ids = [var.security_group_id]
  parameter_group_name   = aws_db_parameter_group.this.name
  publicly_accessible    = false

  allocated_storage     = var.allocated_storage
  max_allocated_storage = 100
  storage_type          = "gp3"
  storage_encrypted     = true
  kms_key_id            = var.kms_key_arn

  # A major-only version lets RDS apply minor upgrades without Terraform drift.
  auto_minor_version_upgrade = true
  # Early morning in Bogotá (UTC-5): backups 03:00-03:30, maintenance Sunday 03:30-04:00.
  backup_window      = "08:00-08:30"
  maintenance_window = "sun:08:30-sun:09:00"

  backup_retention_period   = local.prod ? 7 : 1
  copy_tags_to_snapshot     = true
  deletion_protection       = local.prod
  skip_final_snapshot       = !local.prod
  final_snapshot_identifier = local.prod ? "${local.identifier}-final" : null
  delete_automated_backups  = !local.prod

  enabled_cloudwatch_logs_exports = local.log_types

  performance_insights_enabled          = true
  performance_insights_retention_period = 7
  performance_insights_kms_key_id       = var.kms_key_arn

  tags = {
    Name      = local.identifier
    component = "database"
  }

  # AWS Backup's continuous backup sets the retention to its PITR days and moves the backup window next to the
  # maintenance window; neither is drift.
  # https://docs.aws.amazon.com/aws-backup/latest/devguide/point-in-time-recovery.html#point-in-time-recovery-supported-services
  lifecycle {
    # snapshot_identifier only counts at creation: a later recovery point (or none) must not replace the instance.
    ignore_changes = [backup_retention_period, backup_window, snapshot_identifier]
  }

  depends_on = [aws_cloudwatch_log_group.this]
}
