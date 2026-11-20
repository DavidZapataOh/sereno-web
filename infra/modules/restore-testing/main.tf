data "aws_caller_identity" "current" {}

data "aws_region" "current" {}

locals {
  name = "sereno-${var.env}"
  # Restore testing names allow only letters, digits and underscores.
  plan_name = "sereno_${var.env}"

  region       = data.aws_region.current.region
  document_arn = "arn:aws:ssm:${local.region}::document/AWS-RunShellScript"
  host_arn     = "arn:aws:ec2:${local.region}:${data.aws_caller_identity.current.account_id}:instance/${var.host_instance_id}"
}

# Once a month, AWS Backup restores the latest recovery point of the last day into a new instance, which it deletes
# when the validator reports or the validation window closes. The validator measures RPO and RTO against their
# budgets: https://docs.aws.amazon.com/aws-backup/latest/devguide/restore-testing.html
resource "aws_backup_restore_testing_plan" "this" {
  name                = local.plan_name
  schedule_expression = "cron(0 6 1 * ? *)"

  recovery_point_selection {
    algorithm             = "LATEST_WITHIN_WINDOW"
    include_vaults        = [var.vault_arn]
    recovery_point_types  = ["CONTINUOUS", "SNAPSHOT"]
    selection_window_days = 1
  }

  tags = {
    component = "backup"
  }
}

resource "aws_iam_role" "restore" {
  name = "${local.name}-restore-testing"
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

resource "aws_iam_role_policy_attachment" "restore" {
  role       = aws_iam_role.restore.name
  policy_arn = "arn:aws:iam::aws:policy/service-role/AWSBackupServiceRolePolicyForRestores"
}

# The copy reaches only what the database reaches: its subnets and security group, which admit the host. Metadata keys
# are case-insensitive; list values are JSON arrays:
# https://docs.aws.amazon.com/aws-backup/latest/devguide/restore-testing-inferred-metadata.html
resource "aws_backup_restore_testing_selection" "rds" {
  name                      = "${local.plan_name}_db"
  restore_testing_plan_name = aws_backup_restore_testing_plan.this.name
  protected_resource_type   = "RDS"
  protected_resource_arns   = [var.db_instance_arn]
  iam_role_arn              = aws_iam_role.restore.arn
  validation_window_hours   = 2

  restore_metadata_overrides = {
    dbinstanceclass                 = "db.t4g.micro"
    dbsubnetgroupname               = var.db_subnet_group_name
    vpcsecuritygroupids             = jsonencode([var.db_security_group_id])
    enableiamdatabaseauthentication = "true"
  }

  depends_on = [aws_iam_role_policy_attachment.restore]
}

# The host validates the copy: it shares the database's network, and reaches the AWS APIs, which a function in the
# private subnets could not without a NAT gateway or interface endpoints.
# https://docs.aws.amazon.com/aws-backup/latest/devguide/restore-testing-validation.html
resource "aws_cloudwatch_event_rule" "completed" {
  name        = "${local.name}-restore-test-completed"
  description = "A restore job of the restore testing plan completed"
  event_pattern = jsonencode({
    source        = ["aws.backup"]
    "detail-type" = ["Restore Job State Change"]
    detail = {
      status                = ["COMPLETED"]
      restoreTestingPlanArn = [aws_backup_restore_testing_plan.this.arn]
    }
  })

  tags = {
    component = "backup"
  }
}

# The instance id follows the host: replacing the host updates this target in the same apply.
resource "aws_cloudwatch_event_target" "validate" {
  rule     = aws_cloudwatch_event_rule.completed.name
  arn      = local.document_arn
  role_arn = aws_iam_role.validate.arn

  run_command_targets {
    key    = "InstanceIds"
    values = [var.host_instance_id]
  }

  # The job id comes from AWS Backup's own event; sereno-restore-validator accepts only letters, digits and hyphens.
  input_transformer {
    input_paths = { job = "$.detail.restoreJobId" }
    input_template = jsonencode({
      commands         = ["/usr/local/bin/sereno-restore-validator --job-id <job>"]
      executionTimeout = ["3600"]
    })
  }
}

resource "aws_iam_role" "validate" {
  name = "${local.name}-restore-validation"
  assume_role_policy = jsonencode({
    Version = "2012-10-17"
    Statement = [{
      Effect    = "Allow"
      Principal = { Service = "events.amazonaws.com" }
      Action    = "sts:AssumeRole"
    }]
  })

  tags = {
    component = "backup"
  }
}

# https://docs.aws.amazon.com/eventbridge/latest/userguide/eb-use-identity-based.html
resource "aws_iam_role_policy" "validate" {
  name = "send-command"
  role = aws_iam_role.validate.id
  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [{
      Effect   = "Allow"
      Action   = "ssm:SendCommand"
      Resource = [local.document_arn, local.host_arn]
    }]
  })
}
