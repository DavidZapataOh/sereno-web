mock_provider "aws" {}

# terraform test cannot mock list nested attributes, so the mocked region catalogue is always empty.
# Every run therefore expects the region postcondition to fail, which also shows that it rejects a
# catalogue without the candidate regions; the real apply checks it against Temporal Cloud.
mock_provider "temporalcloud" {}

override_resource {
  target          = aws_secretsmanager_secret.temporal["smoke/temporal-api-key"]
  override_during = plan
  values = {
    arn = "arn:aws:secretsmanager:us-east-1:111111111111:secret:smoke/temporal-api-key-AbCdEf"
  }
}

override_resource {
  target          = aws_secretsmanager_secret.temporal["smoke/temporal-codec-key"]
  override_during = plan
  values = {
    arn = "arn:aws:secretsmanager:us-east-1:111111111111:secret:smoke/temporal-codec-key-GhIjKl"
  }
}

variables {
  staging_account_id = "111111111111"
  enable_host        = true
  enable_temporal    = true
}

run "namespace_in_us_east_1_with_api_keys" {
  command         = plan
  expect_failures = [data.temporalcloud_regions.all]

  assert {
    condition     = temporalcloud_namespace.smoke[0].regions == tolist(["aws-us-east-1"]) && temporalcloud_namespace.smoke[0].api_key_auth
    error_message = "The namespace must live only in aws-us-east-1 and accept API keys."
  }

  assert {
    condition     = temporalcloud_namespace.smoke[0].name == "sereno-smoke" && temporalcloud_namespace.smoke[0].retention_days == 1 && temporalcloud_namespace.smoke[0].accepted_client_ca == null
    error_message = "The namespace must be sereno-smoke, keep history for 1 day and not accept mTLS client certificates."
  }
}

run "temporal_secrets_declared_without_recovery_window" {
  command         = plan
  expect_failures = [data.temporalcloud_regions.all]

  assert {
    condition     = toset(keys(aws_secretsmanager_secret.temporal)) == toset(["smoke/temporal-api-key", "smoke/temporal-codec-key"]) && alltrue([for s in aws_secretsmanager_secret.temporal : s.recovery_window_in_days == 0])
    error_message = "Only the two Temporal secrets are declared, as names without values, and they are deleted without a recovery window."
  }
}

run "host_reads_only_the_temporal_secrets" {
  command         = plan
  expect_failures = [data.temporalcloud_regions.all]

  assert {
    condition = jsondecode(aws_iam_role_policy.host_temporal_secrets[0].policy).Statement == [{
      Effect   = "Allow"
      Action   = "secretsmanager:GetSecretValue"
      Resource = [for s in aws_secretsmanager_secret.temporal : s.arn]
    }]
    error_message = "The host role may only read the values of the two Temporal secrets."
  }
}

run "temporal_needs_the_host" {
  command = plan

  variables {
    enable_host = false
  }

  expect_failures = [var.enable_temporal]
}
