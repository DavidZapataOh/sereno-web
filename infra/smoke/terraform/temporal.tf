# Temporal Cloud namespace reached over its public endpoint with TLS and an API key: no PrivateLink.
# https://docs.temporal.io/cloud/api-keys
# tflint-ignore: terraform_unused_declarations # read only for its postcondition, before anything is created
data "temporalcloud_regions" "all" {
  count = var.enable_temporal ? 1 : 0

  lifecycle {
    postcondition {
      condition     = length(setsubtract(["aws-us-east-1", "aws-sa-east-1"], [for r in self.regions : r.id])) == 0
      error_message = "Temporal Cloud must offer both candidate regions, aws-us-east-1 and aws-sa-east-1."
    }
  }
}

resource "temporalcloud_namespace" "smoke" {
  count = var.enable_temporal ? 1 : 0

  name           = "sereno-smoke"
  regions        = ["aws-us-east-1"]
  api_key_auth   = true
  retention_days = 1

  namespace_lifecycle = {
    # The smoke namespace is deleted in the same session that creates it.
    enable_delete_protection = false
  }
}

# Values are put with the CLI from a file, so they never enter the Terraform state.
resource "aws_secretsmanager_secret" "temporal" {
  for_each = toset(var.enable_temporal ? ["smoke/temporal-api-key", "smoke/temporal-codec-key"] : [])

  name                    = each.key
  recovery_window_in_days = 0
}

resource "aws_iam_role_policy" "host_temporal_secrets" {
  count = var.enable_temporal ? 1 : 0

  name = "read-temporal-secrets"
  role = aws_iam_role.host[0].id
  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [{
      Effect   = "Allow"
      Action   = "secretsmanager:GetSecretValue"
      Resource = [for s in aws_secretsmanager_secret.temporal : s.arn]
    }]
  })
}
