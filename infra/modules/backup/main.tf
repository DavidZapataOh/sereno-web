locals {
  prod = var.env == "prod"
  name = "sereno-${var.env}"

  # Vault Lock refuses copy jobs shorter than the vault's minimum; 35 days is the copies' published retention.
  recovery_min_retention_days = 35
}

resource "aws_backup_vault" "primary" {
  name          = local.name
  kms_key_arn   = var.kms_key_arn
  force_destroy = !local.prod

  tags = {
    component = "backup"
  }
}

# Same-account copies of RDS snapshots are re-encrypted with the destination vault's key:
# https://docs.aws.amazon.com/aws-backup/latest/devguide/encryption.html#copy-encryption
resource "aws_backup_vault" "recovery" {
  count    = var.replicate ? 1 : 0
  provider = aws.recovery

  name          = "${local.name}-recovery"
  kms_key_arn   = var.recovery_kms_key_arn
  force_destroy = !local.prod

  tags = {
    component = "backup"
  }
}

# Compliance mode (changeable_for_days set): after the grace days nobody, the account root included, can delete a
# recovery point before it expires, shorten its retention, or remove the lock.
# https://docs.aws.amazon.com/aws-backup/latest/devguide/vault-lock.html
resource "aws_backup_vault_lock_configuration" "primary" {
  count = var.lock ? 1 : 0

  backup_vault_name   = aws_backup_vault.primary.name
  changeable_for_days = 3
  min_retention_days  = var.pitr_days
}

resource "aws_backup_vault_lock_configuration" "recovery" {
  count    = var.lock && var.replicate ? 1 : 0
  provider = aws.recovery

  backup_vault_name   = aws_backup_vault.recovery[0].name
  changeable_for_days = 3
  min_retention_days  = local.recovery_min_retention_days
}

# Continuous backups cannot be copied to another region, so the daily rule takes a snapshot to copy. A plan's
# selection applies to every rule, and the key store table has no continuous backup in AWS Backup: the continuous
# rule backs it up as a snapshot, which costs nothing at its size.
# https://docs.aws.amazon.com/aws-backup/latest/devguide/point-in-time-recovery.html
resource "aws_backup_plan" "this" {
  name = local.name

  rule {
    rule_name                = "continuous"
    target_vault_name        = aws_backup_vault.primary.name
    schedule                 = "cron(0 5 ? * * *)"
    enable_continuous_backup = true

    lifecycle {
      delete_after = var.pitr_days
    }
  }

  rule {
    rule_name         = "daily"
    target_vault_name = aws_backup_vault.primary.name
    schedule          = "cron(0 8 * * ? *)"

    lifecycle {
      delete_after = var.pitr_days
    }

    dynamic "copy_action" {
      for_each = aws_backup_vault.recovery

      content {
        destination_vault_arn = copy_action.value.arn

        lifecycle {
          delete_after = var.copy_retention_days
        }
      }
    }
  }

  tags = {
    component = "backup"
  }

  # The locks come first, so no recovery point is ever created in an unlocked prod vault.
  depends_on = [aws_backup_vault_lock_configuration.primary, aws_backup_vault_lock_configuration.recovery]
}

resource "aws_iam_role" "backup" {
  name = "${local.name}-backup"
  assume_role_policy = jsonencode({
    Version = "2012-10-17"
    Statement = [{
      Effect    = "Allow"
      Principal = { Service = "backup.amazonaws.com" }
      Action    = "sts:AssumeRole"
    }]
  })

  tags = {
    component = "backup"
  }
}

# Covers RDS (including rds:ModifyDBInstance, which continuous backup needs), DynamoDB and the KMS grants for both.
# https://docs.aws.amazon.com/aws-backup/latest/devguide/iam-service-roles.html
resource "aws_iam_role_policy_attachment" "backup" {
  role       = aws_iam_role.backup.name
  policy_arn = "arn:aws:iam::aws:policy/service-role/AWSBackupServiceRolePolicyForBackup"
}

resource "aws_backup_selection" "this" {
  name         = local.name
  plan_id      = aws_backup_plan.this.id
  iam_role_arn = aws_iam_role.backup.arn
  resources    = [var.db_instance_arn, var.keystore_table_arn]

  depends_on = [aws_iam_role_policy_attachment.backup]
}
