data "aws_caller_identity" "current" {}

locals {
  prefix        = "sereno-${var.stack}"
  function_name = "${local.prefix}-secret-rotation"

  # The rotation function writes the Temporal API key; the operator writes the others.
  # Values never pass through Terraform, so the state holds none of them.
  secrets = {
    "temporal/api-key"           = "Temporal Cloud API key of the workers, rotated every 30 days"
    "temporal/codec-key"         = "AES-256-GCM key of the Temporal payload codec (ADR 0005)"
    "whatsapp/system-user-token" = "Meta system user access token for the WhatsApp Cloud API (ADR 0010)"
    "whatsapp/app-secret"        = "Meta app secret that signs WhatsApp webhooks (ADR 0010)"
    "grafana/tokens"             = "Grafana Cloud tokens: the OpenTelemetry Collector's export token and the API canary's alert-rules read token"
    "telemetry/keys"             = "Bearer token the web sends with its traces, checked by the OpenTelemetry Collector"
    "telemetry/user-hash-key"    = "HMAC key behind sereno.user_hash, read by the API and the worker"
  }
}

resource "aws_secretsmanager_secret" "this" {
  #checkov:skip=CKV_AWS_149:Secrets use the AWS managed key aws/secretsmanager (ADR 0006)
  #checkov:skip=CKV2_AWS_57:Only the Temporal API key has a rotation API; the others are rotated by hand and tracked with the expires-at tag
  for_each = local.secrets

  name                    = "sereno/${var.stack}/${each.key}"
  description             = each.value
  recovery_window_in_days = var.env == "prod" ? 30 : 0

  # A replica keeps the value readable in the recovery region while this region is down.
  # https://docs.aws.amazon.com/secretsmanager/latest/userguide/create-manage-multi-region-secrets.html
  dynamic "replica" {
    for_each = var.replica_region == null ? [] : [var.replica_region]

    content {
      region = replica.value
    }
  }

  tags = {
    component = "secrets"
  }
}

resource "aws_iam_role" "rotation" {
  name = local.function_name
  assume_role_policy = jsonencode({
    Version = "2012-10-17"
    Statement = [{
      Effect    = "Allow"
      Principal = { Service = "lambda.amazonaws.com" }
      Action    = "sts:AssumeRole"
    }]
  })

  tags = {
    component = "secrets"
  }
}

# Secrets on aws/secretsmanager need no KMS grant:
# https://docs.aws.amazon.com/secretsmanager/latest/userguide/rotating-secrets-required-permissions-function.html
resource "aws_iam_role_policy" "rotation" {
  name = "rotate-temporal-api-key"
  role = aws_iam_role.rotation.id
  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        Sid      = "RotateTemporalApiKey"
        Effect   = "Allow"
        Action   = ["secretsmanager:DescribeSecret", "secretsmanager:GetSecretValue", "secretsmanager:ListSecretVersionIds", "secretsmanager:PutSecretValue", "secretsmanager:UpdateSecretVersionStage"]
        Resource = aws_secretsmanager_secret.this["temporal/api-key"].arn
      },
      {
        Sid      = "ReadRotatorKey"
        Effect   = "Allow"
        Action   = ["secretsmanager:GetSecretValue"]
        Resource = var.temporal_rotator_secret_arn
      },
      {
        Sid      = "WriteLogs"
        Effect   = "Allow"
        Action   = ["logs:CreateLogStream", "logs:PutLogEvents"]
        Resource = "${aws_cloudwatch_log_group.rotation.arn}:*"
      },
    ]
  })
}

resource "aws_cloudwatch_log_group" "rotation" {
  #checkov:skip=CKV_AWS_158:CloudWatch Logs default encryption, no KMS key (ADR 0006)
  #checkov:skip=CKV_AWS_338:30 days covers incident review; the function logs steps and key ids, never values
  name              = "/aws/lambda/${local.function_name}"
  retention_in_days = 30

  tags = {
    component = "secrets"
  }
}

resource "aws_lambda_function" "rotation" {
  #checkov:skip=CKV_AWS_117:Calls the public Temporal Cloud and Secrets Manager endpoints; the VPC has no NAT for it
  #checkov:skip=CKV_AWS_116:Failed rotations surface as RotationFailed events and in the function's logs; no consumer for a queue
  #checkov:skip=CKV_AWS_115:New accounts keep all 10 concurrent executions unreserved; rotation runs a few steps a month
  #checkov:skip=CKV_AWS_173:The environment holds only ids and an ARN, no secret
  #checkov:skip=CKV_AWS_272:The zip is built reproducibly from the reviewed commit and pinned by source_code_hash
  #checkov:skip=CKV_AWS_50:A few short steps a month; the logs carry step and key id, and observability is Grafana (ADR 0009)
  function_name    = local.function_name
  role             = aws_iam_role.rotation.arn
  filename         = var.rotation_lambda_zip
  source_code_hash = filebase64sha256(var.rotation_lambda_zip)
  handler          = "bootstrap"
  runtime          = "provided.al2023"
  architectures    = ["arm64"]
  memory_size      = 128
  # testSecret waits up to a minute for a new key to become active.
  timeout = 120

  environment {
    variables = {
      STACK                       = var.stack
      TEMPORAL_SERVICE_ACCOUNT_ID = var.temporal_service_account_id
      TEMPORAL_ADMIN_SECRET_ID    = var.temporal_rotator_secret_arn
    }
  }

  # JSON format lets Lambda pass the level to the runtime; INFO keeps SDK request traces out of the logs.
  logging_config {
    log_format            = "JSON"
    log_group             = aws_cloudwatch_log_group.rotation.name
    application_log_level = "INFO"
    system_log_level      = "INFO"
  }

  tags = {
    component = "secrets"
  }

  depends_on = [aws_iam_role_policy.rotation]
}

# https://docs.aws.amazon.com/lambda/latest/dg/permissions-function-services.html
resource "aws_lambda_permission" "secrets_manager" {
  statement_id   = "SecretsManagerRotation"
  action         = "lambda:InvokeFunction"
  function_name  = aws_lambda_function.rotation.function_name
  principal      = "secretsmanager.amazonaws.com"
  source_arn     = aws_secretsmanager_secret.this["temporal/api-key"].arn
  source_account = data.aws_caller_identity.current.account_id
}

# rotate_immediately mints the first key on apply, once the rotator key exists in bootstrap.
resource "aws_secretsmanager_secret_rotation" "temporal" {
  secret_id           = aws_secretsmanager_secret.this["temporal/api-key"].id
  rotation_lambda_arn = aws_lambda_function.rotation.arn
  rotate_immediately  = true

  rotation_rules {
    schedule_expression = "rate(30 days)"
  }

  depends_on = [aws_lambda_permission.secrets_manager]
}
