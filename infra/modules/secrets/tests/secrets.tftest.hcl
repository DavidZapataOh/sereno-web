# ARNs are computed after apply; fixed values at plan time let the tests compare them.
mock_provider "aws" {
  override_during = plan

  mock_resource "aws_secretsmanager_secret" {
    defaults = {
      arn = "arn:aws:secretsmanager:us-east-1:111111111111:secret:sereno/staging/other-AbCdEf"
    }
  }

  mock_resource "aws_lambda_function" {
    defaults = {
      arn = "arn:aws:lambda:us-east-1:111111111111:function:sereno-staging-secret-rotation"
    }
  }

  mock_resource "aws_cloudwatch_log_group" {
    defaults = {
      arn = "arn:aws:logs:us-east-1:111111111111:log-group:/aws/lambda/sereno-staging-secret-rotation"
    }
  }
}

override_resource {
  target          = aws_secretsmanager_secret.this["temporal/api-key"]
  override_during = plan
  values = {
    arn = "arn:aws:secretsmanager:us-east-1:111111111111:secret:sereno/staging/temporal/api-key-AbCdEf"
    id  = "arn:aws:secretsmanager:us-east-1:111111111111:secret:sereno/staging/temporal/api-key-AbCdEf"
  }
}

override_data {
  target = data.aws_caller_identity.current
  values = {
    account_id = "111111111111"
  }
}

variables {
  env   = "staging"
  stack = "staging"
  # The plan only hashes the file, so any file in the module stands in for the build output.
  rotation_lambda_zip         = "tests/secrets.tftest.hcl"
  temporal_service_account_id = "d6f8a1b2c3d44e5f8a9b0c1d2e3f4a5b"
  temporal_rotator_secret_arn = "arn:aws:secretsmanager:us-east-1:111111111111:secret:sereno/staging/temporal/admin-api-key-AbCdEf"
}

run "names_and_managed_encryption" {
  command = plan

  assert {
    condition     = sort(keys(output.secret_arns)) == tolist(["grafana/tokens", "telemetry/keys", "telemetry/user-hash-key", "temporal/api-key", "temporal/codec-key", "whatsapp/app-secret", "whatsapp/system-user-token"])
    error_message = "The module must hold exactly the host's secrets."
  }

  assert {
    condition     = alltrue([for k, s in aws_secretsmanager_secret.this : s.name == "sereno/${var.stack}/${k}" && output.secret_names[k] == s.name])
    error_message = "Every secret must be named sereno/<stack>/<key> and exposed by name."
  }

  assert {
    condition     = alltrue([for s in aws_secretsmanager_secret.this : s.kms_key_id == null])
    error_message = "Secrets must use the AWS managed key aws/secretsmanager."
  }
}

run "staging_secrets_delete_at_once" {
  command = plan

  assert {
    condition     = alltrue([for s in aws_secretsmanager_secret.this : s.recovery_window_in_days == 0])
    error_message = "Staging secrets must delete without a recovery window so the next session can recreate them."
  }
}

run "prod_secrets_keep_30_days_of_recovery" {
  command = plan

  variables {
    env                         = "prod"
    stack                       = "prod"
    temporal_rotator_secret_arn = "arn:aws:secretsmanager:us-east-1:111111111111:secret:sereno/prod/temporal/admin-api-key-AbCdEf"
  }

  assert {
    condition     = alltrue([for s in aws_secretsmanager_secret.this : s.recovery_window_in_days == 30])
    error_message = "Prod secrets must keep a 30-day recovery window."
  }

  assert {
    condition     = aws_lambda_function.rotation.function_name == "sereno-prod-secret-rotation" && aws_lambda_function.rotation.environment[0].variables.STACK == "prod"
    error_message = "The rotation function must be named and configured for its stack."
  }
}

run "temporal_key_rotates_every_30_days_and_on_creation" {
  command = plan

  assert {
    condition     = aws_secretsmanager_secret_rotation.temporal.secret_id == aws_secretsmanager_secret.this["temporal/api-key"].id
    error_message = "Only the Temporal API key is rotated."
  }

  assert {
    condition     = aws_secretsmanager_secret_rotation.temporal.rotation_rules[0].schedule_expression == "rate(30 days)"
    error_message = "The Temporal API key must rotate every 30 days."
  }

  assert {
    condition     = aws_secretsmanager_secret_rotation.temporal.rotate_immediately == true
    error_message = "The first key must be minted when rotation is configured."
  }

  assert {
    condition     = aws_secretsmanager_secret_rotation.temporal.rotation_lambda_arn == aws_lambda_function.rotation.arn
    error_message = "The rotation must call the rotation function."
  }
}

run "lambda_arm64_scoped_permission" {
  command = plan

  assert {
    condition     = aws_lambda_function.rotation.architectures == tolist(["arm64"]) && aws_lambda_function.rotation.runtime == "provided.al2023" && aws_lambda_function.rotation.handler == "bootstrap"
    error_message = "The function must run the arm64 bootstrap on provided.al2023."
  }

  assert {
    condition     = aws_lambda_function.rotation.function_name == "sereno-staging-secret-rotation" && aws_lambda_function.rotation.timeout >= 120
    error_message = "The function must be named for its stack and have at least 120 s to wait for a new key."
  }

  assert {
    condition     = aws_lambda_function.rotation.source_code_hash == filebase64sha256(var.rotation_lambda_zip) && aws_lambda_function.rotation.filename == var.rotation_lambda_zip
    error_message = "The function must deploy the given zip and redeploy only when its contents change."
  }

  assert {
    condition = aws_lambda_function.rotation.environment[0].variables == tomap({
      STACK                       = "staging"
      TEMPORAL_SERVICE_ACCOUNT_ID = var.temporal_service_account_id
      TEMPORAL_ADMIN_SECRET_ID    = var.temporal_rotator_secret_arn
    })
    error_message = "The function environment must carry exactly the stack, the service account and the rotator secret."
  }

  assert {
    condition     = aws_lambda_function.rotation.logging_config[0].log_group == aws_cloudwatch_log_group.rotation.name && aws_lambda_function.rotation.logging_config[0].application_log_level == "INFO"
    error_message = "The function must log at INFO into its own log group."
  }

  assert {
    condition     = aws_cloudwatch_log_group.rotation.name == "/aws/lambda/sereno-staging-secret-rotation" && aws_cloudwatch_log_group.rotation.retention_in_days == 30
    error_message = "The function's log group must keep 30 days."
  }

  assert {
    condition     = aws_lambda_permission.secrets_manager.principal == "secretsmanager.amazonaws.com" && aws_lambda_permission.secrets_manager.action == "lambda:InvokeFunction"
    error_message = "Only Secrets Manager may invoke the function."
  }

  assert {
    condition     = aws_lambda_permission.secrets_manager.source_account == "111111111111" && aws_lambda_permission.secrets_manager.source_arn == aws_secretsmanager_secret.this["temporal/api-key"].arn
    error_message = "The invoke permission must be limited to the Temporal API key secret in this account."
  }
}

run "rotation_role_least_privilege" {
  command = plan

  assert {
    condition     = jsondecode(aws_iam_role.rotation.assume_role_policy).Statement[0].Principal.Service == "lambda.amazonaws.com"
    error_message = "Only Lambda may assume the rotation role."
  }

  assert {
    condition = [
      for s in jsondecode(aws_iam_role_policy.rotation.policy).Statement : s
      if s.Resource == aws_secretsmanager_secret.this["temporal/api-key"].arn
      ] == [{
        Sid      = "RotateTemporalApiKey"
        Effect   = "Allow"
        Action   = ["secretsmanager:DescribeSecret", "secretsmanager:GetSecretValue", "secretsmanager:ListSecretVersionIds", "secretsmanager:PutSecretValue", "secretsmanager:UpdateSecretVersionStage"]
        Resource = aws_secretsmanager_secret.this["temporal/api-key"].arn
    }]
    error_message = "The role may describe, read, list the versions of, write and stage only the Temporal API key."
  }

  assert {
    condition = [
      for s in jsondecode(aws_iam_role_policy.rotation.policy).Statement : s
      if s.Resource == var.temporal_rotator_secret_arn
      ] == [{
        Sid      = "ReadRotatorKey"
        Effect   = "Allow"
        Action   = ["secretsmanager:GetSecretValue"]
        Resource = var.temporal_rotator_secret_arn
    }]
    error_message = "The role may only read the rotator key."
  }

  assert {
    condition     = length(jsondecode(aws_iam_role_policy.rotation.policy).Statement) == 3
    error_message = "The role holds only the two secret statements and the log statement."
  }

  assert {
    condition = [
      for s in jsondecode(aws_iam_role_policy.rotation.policy).Statement : s
      if s.Sid == "WriteLogs"
      ] == [{
        Sid      = "WriteLogs"
        Effect   = "Allow"
        Action   = ["logs:CreateLogStream", "logs:PutLogEvents"]
        Resource = "${aws_cloudwatch_log_group.rotation.arn}:*"
    }]
    error_message = "The role may only write to the function's own log group."
  }
}

run "rotator_key_never_reaches_the_host_set" {
  command = plan

  assert {
    condition     = !contains(values(output.secret_arns), var.temporal_rotator_secret_arn)
    error_message = "The rotator key must not be among the secrets handed to the host."
  }

  assert {
    condition     = alltrue([for k in keys(aws_secretsmanager_secret.this) : !strcontains(k, "admin")])
    error_message = "The rotator key lives in bootstrap, never in this module."
  }
}

run "manual_secrets_track_expiry" {
  command = plan

  assert {
    condition     = alltrue([for s in aws_secretsmanager_secret.this : !contains(keys(s.tags), "expires-at")])
    error_message = "expires-at is written out of band on manual secrets, so the plan must not set it."
  }

  assert {
    condition     = alltrue([for s in aws_secretsmanager_secret.this : s.tags.component == "secrets"])
    error_message = "Every secret must carry the component tag."
  }
}

run "no_replicas_by_default" {
  command = plan

  assert {
    condition     = alltrue([for s in aws_secretsmanager_secret.this : length(s.replica) == 0])
    error_message = "Without a replica region the secrets live in one region."
  }
}

# A replica stays readable when its primary's region is down, with the same value: the codec key above all.
run "replicas_in_the_recovery_region" {
  command = plan

  variables {
    replica_region = "us-east-2"
  }

  assert {
    condition     = alltrue([for s in aws_secretsmanager_secret.this : [for r in s.replica : r.region] == ["us-east-2"]])
    error_message = "Every secret must have a replica in the recovery region."
  }
}
