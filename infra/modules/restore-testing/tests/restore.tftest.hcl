mock_provider "aws" {
  mock_data "aws_caller_identity" {
    defaults = {
      account_id = "111111111111"
    }
  }

  mock_data "aws_region" {
    defaults = {
      region = "us-east-1"
    }
  }
}

# The target and the selection name their roles by ARN, which are unknown at plan without overrides.
override_resource {
  target          = aws_iam_role.restore
  override_during = plan
  values = {
    arn = "arn:aws:iam::111111111111:role/sereno-prod-restore-testing"
  }
}

override_resource {
  target          = aws_iam_role.validate
  override_during = plan
  values = {
    arn = "arn:aws:iam::111111111111:role/sereno-prod-restore-validation"
  }
}

variables {
  env                  = "prod"
  vault_arn            = "arn:aws:backup:us-east-1:111111111111:backup-vault:sereno-prod"
  db_instance_arn      = "arn:aws:rds:us-east-1:111111111111:db:sereno-prod"
  db_subnet_group_name = "sereno-prod"
  db_security_group_id = "sg-0123456789abcdef0"
  host_instance_id     = "i-0123456789abcdef0"
}

run "restore_testing_runs_monthly_on_continuous_points" {
  command = plan

  assert {
    condition     = aws_backup_restore_testing_plan.this.schedule_expression == "cron(0 6 1 * ? *)"
    error_message = "The restore test runs on the 1st of every month at 06:00 UTC."
  }

  assert {
    condition     = contains(aws_backup_restore_testing_plan.this.recovery_point_selection[0].recovery_point_types, "CONTINUOUS")
    error_message = "The restore test must be able to restore the continuous (PITR) point."
  }

  assert {
    condition     = aws_backup_restore_testing_selection.rds.protected_resource_type == "RDS"
    error_message = "The restore test restores the RDS instance."
  }

  assert {
    condition = (
      aws_backup_restore_testing_plan.this.recovery_point_selection[0].algorithm == "LATEST_WITHIN_WINDOW"
      && aws_backup_restore_testing_plan.this.recovery_point_selection[0].selection_window_days == 1
      && aws_backup_restore_testing_plan.this.recovery_point_selection[0].recovery_point_types == toset(["CONTINUOUS"])
      && aws_backup_restore_testing_plan.this.recovery_point_selection[0].include_vaults == toset([var.vault_arn])
    )
    error_message = "The test restores the latest continuous point of the last day, never a daily snapshot, from the stack's vault only."
  }

  assert {
    condition = (
      aws_backup_restore_testing_selection.rds.protected_resource_arns == toset([var.db_instance_arn])
      && aws_backup_restore_testing_selection.rds.restore_testing_plan_name == aws_backup_restore_testing_plan.this.name
      && aws_backup_restore_testing_selection.rds.validation_window_hours == 2
      && aws_backup_restore_testing_selection.rds.iam_role_arn == "arn:aws:iam::111111111111:role/sereno-prod-restore-testing"
    )
    error_message = "The selection restores only the stack's instance and keeps it 2 hours at most for validation."
  }
}

run "restored_copy_is_private_small_and_iam_authenticated" {
  command = plan

  assert {
    condition = aws_backup_restore_testing_selection.rds.restore_metadata_overrides == tomap({
      dbinstanceclass                 = "db.t4g.micro"
      dbsubnetgroupname               = "sereno-prod"
      vpcsecuritygroupids             = "[\"sg-0123456789abcdef0\"]"
      enableiamdatabaseauthentication = "true"
      publiclyaccessible              = "false"
    })
    error_message = "The copy is a private db.t4g.micro in the database's subnets and security group, signed in to with IAM tokens."
  }

  assert {
    condition = (
      aws_iam_role_policy_attachment.restore.policy_arn == "arn:aws:iam::aws:policy/service-role/AWSBackupServiceRolePolicyForRestores"
      && jsondecode(aws_iam_role.restore.assume_role_policy).Statement[0].Principal.Service == "backup.amazonaws.com"
    )
    error_message = "Restores run as a role AWS Backup assumes, with the managed restore policy."
  }
}

run "completion_runs_validator_on_host" {
  command = plan

  assert {
    condition     = aws_cloudwatch_event_target.validate.run_command_targets[0].key == "InstanceIds" && strcontains(aws_cloudwatch_event_target.validate.input_transformer[0].input_template, "restore-validator --job-id")
    error_message = "A completed restore test runs the validator on the host through Run Command."
  }

  # EventBridge replaces only a literal <job>; jsonencode would have written it as \u003cjob\u003e.
  assert {
    condition = (
      strcontains(aws_cloudwatch_event_target.validate.input_transformer[0].input_template, "\"/usr/local/bin/sereno-restore-validator --job-id <job>\"")
      && !strcontains(aws_cloudwatch_event_target.validate.input_transformer[0].input_template, "\\u003c")
    )
    error_message = "The input template must carry the <job> placeholder literally, inside the command."
  }

  assert {
    condition = (
      aws_cloudwatch_event_target.validate.run_command_targets[0].values == tolist([var.host_instance_id])
      && aws_cloudwatch_event_target.validate.arn == "arn:aws:ssm:us-east-1::document/AWS-RunShellScript"
      && aws_cloudwatch_event_target.validate.input_transformer[0].input_paths == tomap({ job = "$.detail.restoreJobId" })
      && jsondecode(aws_cloudwatch_event_target.validate.input_transformer[0].input_template) == {
        commands         = ["/usr/local/bin/sereno-restore-validator --job-id <job>"]
        executionTimeout = ["3600"]
      }
      && aws_cloudwatch_event_target.validate.rule == aws_cloudwatch_event_rule.completed.name
    )
    error_message = "The target runs sereno-restore-validator on the job of the event, on the stack's host only, for an hour at most."
  }

  assert {
    condition = jsondecode(aws_cloudwatch_event_rule.completed.event_pattern) == {
      source        = ["aws.backup"]
      "detail-type" = ["Restore Job State Change"]
      detail = {
        status                = ["COMPLETED"]
        resourceType          = ["RDS"]
        restoreTestingPlanArn = [{ exists = true }]
      }
    }
    error_message = "Only a completed RDS restore job of a restore test runs the validator."
  }

  assert {
    condition = (
      aws_cloudwatch_event_target.validate.role_arn == "arn:aws:iam::111111111111:role/sereno-prod-restore-validation"
      && jsondecode(aws_iam_role.validate.assume_role_policy).Statement[0].Principal.Service == "events.amazonaws.com"
      && jsondecode(aws_iam_role_policy.validate.policy).Statement == [{
        Effect = "Allow"
        Action = "ssm:SendCommand"
        Resource = [
          "arn:aws:ssm:us-east-1::document/AWS-RunShellScript",
          "arn:aws:ec2:us-east-1:111111111111:instance/i-0123456789abcdef0",
        ]
      }]
    )
    error_message = "EventBridge may send only AWS-RunShellScript, and only to the stack's host."
  }
}

run "names_follow_env" {
  command = plan

  variables {
    env = "staging"
  }

  assert {
    condition = (
      aws_backup_restore_testing_plan.this.name == "sereno_staging"
      && aws_backup_restore_testing_selection.rds.name == "sereno_staging_db"
      && aws_cloudwatch_event_rule.completed.name == "sereno-staging-restore-test-completed"
    )
    error_message = "Names carry the environment; restore testing names allow only letters, digits and underscores."
  }
}

run "rejects_unknown_env" {
  command = plan

  variables {
    env = "dev"
  }

  expect_failures = [var.env]
}
