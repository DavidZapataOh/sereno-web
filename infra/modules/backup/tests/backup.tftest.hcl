mock_provider "aws" {}

mock_provider "aws" {
  alias = "recovery"
}

# The copy rule names the recovery vault by ARN, which is unknown at plan without an override.
override_resource {
  target          = aws_backup_vault.recovery
  override_during = plan
  values = {
    arn = "arn:aws:backup:us-east-2:111111111111:backup-vault:sereno-prod-recovery"
  }
}

variables {
  env                  = "prod"
  db_instance_arn      = "arn:aws:rds:us-east-1:111111111111:db:sereno-prod"
  keystore_table_arn   = "arn:aws:dynamodb:us-east-1:111111111111:table/sereno-keystore"
  kms_key_arn          = "arn:aws:kms:us-east-1:111111111111:key/mrk-0f1e2d3c4b5a69788796a5b4c3d2e1f0"
  recovery_kms_key_arn = "arn:aws:kms:us-east-2:111111111111:key/mrk-0f1e2d3c4b5a69788796a5b4c3d2e1f0"
  replicate            = true
  lock                 = true
}

run "prod_vaults_locked_in_compliance_mode" {
  command = plan

  assert {
    condition = (
      aws_backup_vault_lock_configuration.primary[0].changeable_for_days == 3
      && aws_backup_vault_lock_configuration.primary[0].min_retention_days == 7
      && aws_backup_vault_lock_configuration.primary[0].max_retention_days == 35
      && aws_backup_vault_lock_configuration.primary[0].backup_vault_name == "sereno-prod"
    )
    error_message = "The primary vault must lock in compliance mode (3-day grace), keeping recovery points between the PITR retention and 35 days."
  }

  assert {
    condition = (
      aws_backup_vault_lock_configuration.recovery[0].changeable_for_days == 3
      && aws_backup_vault_lock_configuration.recovery[0].min_retention_days == 35
      && aws_backup_vault_lock_configuration.recovery[0].max_retention_days == 40
      && aws_backup_vault_lock_configuration.recovery[0].backup_vault_name == "sereno-prod-recovery"
    )
    error_message = "The recovery vault must lock in compliance mode (3-day grace), keeping copies between 35 and 40 days."
  }

  assert {
    condition     = !aws_backup_vault.primary.force_destroy && !aws_backup_vault.recovery[0].force_destroy
    error_message = "Prod vaults must never be destroyed with their recovery points."
  }
}

run "continuous_pitr_and_daily_cross_region_copy" {
  command = plan

  assert {
    condition = (
      one([for r in aws_backup_plan.this.rule : r if r.rule_name == "continuous"]).enable_continuous_backup
      && one(one([for r in aws_backup_plan.this.rule : r if r.rule_name == "continuous"]).lifecycle).delete_after == 7
      && one([for r in aws_backup_plan.this.rule : r if r.rule_name == "continuous"]).target_vault_name == "sereno-prod"
      && one([for r in aws_backup_plan.this.rule : r if r.rule_name == "continuous"]).schedule == "cron(0 4 ? * * *)"
    )
    error_message = "The continuous rule must keep 7 days of PITR in the primary vault, running at 04:00 UTC."
  }

  assert {
    condition = (
      one([for r in aws_backup_plan.this.rule : r if r.rule_name == "daily"]).schedule == "cron(0 5 * * ? *)"
      && one([for r in aws_backup_plan.this.rule : r if r.rule_name == "daily"]).enable_continuous_backup != true
      && one(one([for r in aws_backup_plan.this.rule : r if r.rule_name == "daily"]).lifecycle).delete_after >= 7
    )
    error_message = "The daily rule must snapshot at 05:00 UTC, after the continuous rule and away from RDS's Sunday 08:30 UTC maintenance, and keep its primary copy at least as long as the vault lock's minimum."
  }

  assert {
    condition = (
      one(one([for r in aws_backup_plan.this.rule : r if r.rule_name == "daily"]).copy_action).destination_vault_arn == "arn:aws:backup:us-east-2:111111111111:backup-vault:sereno-prod-recovery"
      && one(one(one([for r in aws_backup_plan.this.rule : r if r.rule_name == "daily"]).copy_action).lifecycle).delete_after == 35
    )
    error_message = "The daily snapshot must be copied to the recovery vault and kept there 35 days."
  }

  assert {
    condition     = toset(aws_backup_selection.this.resources) == toset([var.db_instance_arn, var.keystore_table_arn])
    error_message = "The plan must protect the database and the key store table, and nothing else."
  }
}

run "vaults_encrypted_with_customer_keys" {
  command = plan

  assert {
    condition     = aws_backup_vault.primary.kms_key_arn == var.kms_key_arn && aws_backup_vault.recovery[0].kms_key_arn == var.recovery_kms_key_arn
    error_message = "The vaults must be encrypted with the db key and its replica in the recovery region."
  }

  assert {
    condition     = aws_backup_vault.primary.name == "sereno-prod" && aws_backup_vault.recovery[0].name == "sereno-prod-recovery"
    error_message = "Vaults are named sereno-<env> and sereno-<env>-recovery."
  }
}

run "backups_run_as_their_own_service_role" {
  command = plan

  assert {
    condition = (
      jsondecode(aws_iam_role.backup.assume_role_policy).Statement[0].Principal.Service == "backup.amazonaws.com"
      && aws_iam_role_policy_attachment.backup.policy_arn == "arn:aws:iam::aws:policy/service-role/AWSBackupServiceRolePolicyForBackup"
    )
    error_message = "AWS Backup must assume a role that carries only the AWS managed backup policy."
  }
}

run "staging_is_unlocked_and_short" {
  command = plan

  variables {
    env                  = "staging"
    db_instance_arn      = "arn:aws:rds:us-east-1:111111111111:db:sereno-staging"
    kms_key_arn          = "arn:aws:kms:us-east-1:111111111111:key/0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0"
    recovery_kms_key_arn = null
    replicate            = false
    lock                 = false
    copy_retention_days  = 1
  }

  assert {
    condition     = length(aws_backup_vault_lock_configuration.primary) == 0 && length(aws_backup_vault_lock_configuration.recovery) == 0
    error_message = "Staging vaults must not be locked."
  }

  assert {
    condition     = aws_backup_vault.primary.force_destroy
    error_message = "Staging's vault must go with its recovery points when the session ends."
  }

  assert {
    condition = (
      length(aws_backup_vault.recovery) == 0
      && length(one([for r in aws_backup_plan.this.rule : r if r.rule_name == "daily"]).copy_action) == 0
    )
    error_message = "Staging has no recovery-region keys, so it copies nothing there."
  }
}

run "staging_drill_copies_for_a_day" {
  command = plan

  variables {
    env                 = "staging"
    lock                = false
    copy_retention_days = 1
  }

  assert {
    condition = (
      length(aws_backup_vault_lock_configuration.recovery) == 0
      && aws_backup_vault.recovery[0].force_destroy
      && one(one(one([for r in aws_backup_plan.this.rule : r if r.rule_name == "daily"]).copy_action).lifecycle).delete_after == 1
    )
    error_message = "A staging session with recovery keys copies unlocked, for one day, into a vault it can destroy."
  }
}

run "locked_copies_must_outlive_the_lock" {
  command = plan

  variables {
    copy_retention_days = 1
  }

  expect_failures = [var.copy_retention_days]
}

run "pitr_retention_is_capped_at_35_days" {
  command = plan

  variables {
    pitr_days = 36
  }

  expect_failures = [var.pitr_days]
}

run "replication_needs_the_recovery_key" {
  command = plan

  variables {
    recovery_kms_key_arn = null
  }

  expect_failures = [var.recovery_kms_key_arn]
}

run "locked_copies_must_fit_the_lock_maximum" {
  command = plan

  variables {
    copy_retention_days = 41
  }

  expect_failures = [var.copy_retention_days]
}

# Recovering the key store in the recovery region is an AWS Backup restore job, run with this role as AWS's
# default service role would be: https://docs.aws.amazon.com/aws-backup/latest/devguide/iam-service-roles.html
run "the_role_also_restores" {
  command = plan

  override_resource {
    target          = aws_iam_role.backup
    override_during = plan
    values = {
      arn = "arn:aws:iam::111111111111:role/sereno-prod-backup"
    }
  }

  assert {
    condition     = aws_iam_role_policy_attachment.restore.policy_arn == "arn:aws:iam::aws:policy/service-role/AWSBackupServiceRolePolicyForRestores" && aws_iam_role_policy_attachment.restore.role == aws_iam_role.backup.name
    error_message = "The backup role must carry AWS's restore policy, so a restore job can run with it."
  }

  assert {
    condition     = output.role_arn == aws_iam_role.backup.arn
    error_message = "The module must report the role restore jobs run with."
  }
}
