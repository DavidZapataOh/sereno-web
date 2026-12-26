# Data sources return random strings under mocks; the provider validates account ids and regions.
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

mock_provider "aws" {
  alias = "recovery"

  mock_data "aws_caller_identity" {
    defaults = {
      account_id = "111111111111"
    }
  }

  mock_data "aws_region" {
    defaults = {
      region = "us-east-2"
    }
  }
}

mock_provider "cloudflare" {}

mock_provider "temporalcloud" {}

mock_provider "sentry" {}

mock_provider "vercel" {}

variables {
  env                  = "prod"
  enabled              = true
  cidr                 = "10.30.0.0/16"
  break_glass_role_arn = "arn:aws:iam::111111111111:role/break-glass"
  cloudflare_zone_id   = "0123456789abcdef0123456789abcdef"
  vercel_team_id       = "team_0123456789abcdefghijklmn"
  vercel_project_id    = "prj_0123456789abcdefghijklmnopqr"
  sentry_organization  = "sereno-kx"
  sentry_team          = "sereno"
  # The plan only hashes the file, so any file in the module stands in for the build output.
  rotation_lambda_zip         = "tests/platform.tftest.hcl"
  grafana_otlp_endpoint       = "https://otlp-gateway-prod-us-east-6.grafana.net/otlp"
  grafana_instance_id         = "1928803"
  grafana_url                 = "https://shorthaddock1971.grafana.net"
  artifacts_bucket_name       = "sereno-artifacts-111111111111"
  temporal_rotator_secret_arn = "arn:aws:secretsmanager:us-east-1:111111111111:secret:sereno/prod/temporal/rotator-api-key-AbCdEf"
}

run "ssm_contract_is_exact" {
  command = plan

  assert {
    condition = sort(keys(aws_ssm_parameter.this)) == tolist([
      "database/endpoint",
      "database/instance_arn",
      "database/master_secret_arn",
      "database/port",
      "database/resource_id",
      "dns/api_domain",
      "host/instance_id",
      "host/public_ip",
      "host/role_arn",
      "keystore/table_arn",
      "keystore/table_name",
      "kms/db_key_arn",
      "kms/enclave_key_arn",
      "kms/keystore_key_arn",
      "kms/objects_key_arn",
      "network/db_subnet_ids",
      "network/host_security_group_id",
      "network/public_subnet_id",
      "network/vpc_id",
      "storage/artifacts_bucket",
      "storage/documents_bucket",
      "telemetry/sentry_dsn/api",
      "telemetry/sentry_dsn/web",
      "telemetry/sentry_dsn/worker",
      "temporal/address",
      "temporal/namespace",
      "temporal/service_account_id",
    ])
    error_message = "The SSM parameters must be exactly the contract other plans consume."
  }

  assert {
    condition     = aws_ssm_parameter.this["network/db_subnet_ids"].type == "StringList"
    error_message = "network/db_subnet_ids must be a StringList."
  }

  assert {
    condition     = alltrue([for k, p in aws_ssm_parameter.this : p.type == "String" if k != "network/db_subnet_ids"])
    error_message = "Every other contract parameter must be a plain String."
  }

  assert {
    condition     = alltrue([for k, p in aws_ssm_parameter.this : p.name == "/sereno/prod/${k}" && p.tier == "Standard"])
    error_message = "Contract parameters must be named /sereno/<stack>/<key> on the free Standard tier."
  }

  assert {
    condition     = nonsensitive(aws_ssm_parameter.this["dns/api_domain"].insecure_value) == "api.sereno.finance" && output.api_url == "https://api.sereno.finance"
    error_message = "The prod API is api.sereno.finance."
  }

  assert {
    condition     = nonsensitive(aws_ssm_parameter.this["storage/artifacts_bucket"].insecure_value) == "sereno-artifacts-111111111111"
    error_message = "The artifacts bucket comes from bootstrap, not from the stack."
  }
}

run "prod_replicates_keys_and_runs_detection" {
  command = plan

  assert {
    condition     = sort(keys(module.kms[0].replica_key_arns)) == tolist(["db", "keystore", "objects"])
    error_message = "Prod keys must be Multi-Region with replicas: multi_region cannot change after the first apply."
  }

  assert {
    condition     = module.secrets[0].replica_region == "us-east-2"
    error_message = "Prod secrets must stay readable in the recovery region."
  }

  assert {
    condition     = length(module.security) == 1 && length(module.temporal) == 1 && length(module.telemetry) == 1
    error_message = "Prod runs detection and owns its Temporal namespace and the Sentry projects."
  }

  assert {
    condition     = aws_cloudwatch_metric_alarm.db_freeable_memory[0].metric_name == "FreeableMemory" && aws_cloudwatch_metric_alarm.db_freeable_memory[0].threshold == 536870912
    error_message = "Prod watches database memory: IAM authentication uses up to 1 GiB on a 2 GiB instance (ADR 0006)."
  }

  # Vault Lock in compliance mode cannot be undone three days after the apply.
  assert {
    condition = (
      module.backup[0].vault_name == "sereno-prod"
      && module.backup[0].lock_retention_days == { primary = { min = 7, max = 35 }, recovery = { min = 35, max = 40 } }
    )
    error_message = "Prod locks both vaults: 7 to 35 days in the primary, 35 to 40 days for the copies in the recovery region."
  }

  assert {
    condition     = length(module.restore_testing) == 1
    error_message = "Prod tests a restore of its database every month."
  }
}

run "services_receive_the_env_contract" {
  command = plan

  assert {
    condition = sort(keys(local.service_env)) == tolist([
      "DOCUMENTS_BUCKET",
      "OBJECT_PREFIX",
      "OTEL_EXPORTER_OTLP_ENDPOINT",
      "SENTRY_DSN_API",
      "SENTRY_DSN_WORKER",
      "SERENO_ENV",
      "TELEMETRY_USER_HASH_KEY_SECRET_ID",
      "TEMPORAL_ADDRESS",
      "TEMPORAL_API_KEY_SECRET_ID",
      "TEMPORAL_CODEC_KEY_SECRET_ID",
      "TEMPORAL_NAMESPACE",
    ])
    error_message = "The host must receive exactly the services' environment contract; it adds DATABASE_HOST, DATABASE_PORT and DATABASE_NAME itself."
  }

  assert {
    condition = (
      local.service_env["SERENO_ENV"] == "prod" &&
      local.service_env["TEMPORAL_API_KEY_SECRET_ID"] == "sereno/prod/temporal/api-key" &&
      local.service_env["TEMPORAL_CODEC_KEY_SECRET_ID"] == "sereno/prod/temporal/codec-key" &&
      local.service_env["OTEL_EXPORTER_OTLP_ENDPOINT"] == "http://127.0.0.1:4317" &&
      local.service_env["TELEMETRY_USER_HASH_KEY_SECRET_ID"] == "sereno/prod/telemetry/user-hash-key"
    )
    error_message = "The env contract names secrets by name and points OpenTelemetry at the local Collector."
  }
}

run "names_follow_stack" {
  command = plan

  variables {
    env                  = "staging"
    cidr                 = "10.20.0.0/16"
    break_glass_role_arn = null
    vercel_team_id       = null
    vercel_project_id    = null
    sentry_organization  = null
    sentry_team          = null
    sentry_dsns = {
      api    = "https://0123456789abcdef0123456789abcdef@o1.ingest.us.sentry.io/1"
      worker = "https://0123456789abcdef0123456789abcdef@o1.ingest.us.sentry.io/2"
      web    = "https://0123456789abcdef0123456789abcdef@o1.ingest.us.sentry.io/3"
    }
    temporal = {
      namespace          = "sereno-staging.abcde"
      address            = "us-east-1.aws.api.temporal.io:7233"
      service_account_id = "d6f8a1b2c3d44e5f8a9b0c1d2e3f4a5b"
    }
    temporal_rotator_secret_arn = "arn:aws:secretsmanager:us-east-1:111111111111:secret:sereno/staging/temporal/rotator-api-key-AbCdEf"
  }

  assert {
    condition     = length(aws_ssm_parameter.this) == 27 && alltrue([for p in aws_ssm_parameter.this : startswith(p.name, "/sereno/staging/")])
    error_message = "Every staging contract parameter must live under /sereno/staging/."
  }

  assert {
    condition = (
      nonsensitive(aws_ssm_parameter.this["dns/api_domain"].insecure_value) == "api.staging.sereno.finance" &&
      nonsensitive(aws_ssm_parameter.this["temporal/namespace"].insecure_value) == "sereno-staging.abcde" &&
      nonsensitive(aws_ssm_parameter.this["telemetry/sentry_dsn/web"].insecure_value) == "https://0123456789abcdef0123456789abcdef@o1.ingest.us.sentry.io/3"
    )
    error_message = "Staging publishes its own hostname, the persistent namespace and the shared Sentry DSNs."
  }

  assert {
    condition     = length(module.kms[0].replica_key_arns) == 0
    error_message = "Staging keys are single-Region."
  }

  assert {
    condition = (
      module.backup[0].vault_name == "sereno-staging"
      && module.backup[0].recovery_vault_arn == null
      && alltrue([for bounds in values(module.backup[0].lock_retention_days) : bounds == null])
    )
    error_message = "Staging backs up into one unlocked vault and copies nothing to the recovery region, where it has no keys."
  }

  assert {
    condition     = length(module.security) == 0 && length(module.temporal) == 0 && length(module.telemetry) == 0 && length(aws_cloudwatch_metric_alarm.db_freeable_memory) == 0 && length(module.restore_testing) == 0
    error_message = "Staging runs no detection, alarms, scheduled restore tests or Sentry projects, and never owns the persistent namespace."
  }
}

run "disabled_creates_nothing" {
  command = plan

  variables {
    env                  = "staging"
    enabled              = false
    cidr                 = "10.20.0.0/16"
    break_glass_role_arn = null
    vercel_team_id       = null
    vercel_project_id    = null
    sentry_organization  = null
    sentry_team          = null
    sentry_dsns = {
      api    = "https://0123456789abcdef0123456789abcdef@o1.ingest.us.sentry.io/1"
      worker = "https://0123456789abcdef0123456789abcdef@o1.ingest.us.sentry.io/2"
      web    = "https://0123456789abcdef0123456789abcdef@o1.ingest.us.sentry.io/3"
    }
    temporal = {
      namespace          = "sereno-staging.abcde"
      address            = "us-east-1.aws.api.temporal.io:7233"
      service_account_id = "d6f8a1b2c3d44e5f8a9b0c1d2e3f4a5b"
    }
  }

  assert {
    condition = (
      length(module.kms) + length(module.network) + length(module.database) + length(module.storage) +
      length(module.keystore) + length(module.secrets) + length(module.host) + length(module.dns) +
      length(module.temporal) + length(module.security) + length(module.telemetry) + length(module.backup) +
      length(module.restore_testing) == 0
    )
    error_message = "A disabled stack must instantiate no module."
  }

  assert {
    condition     = length(aws_ssm_parameter.this) == 0 && length(vercel_project_environment_variable.api_origin) == 0 && length(vercel_project_environment_variable.otel_traces_endpoint) == 0 && length(vercel_project_environment_variable.sentry_dsn) == 0 && length(aws_cloudwatch_metric_alarm.db_freeable_memory) == 0
    error_message = "A disabled stack must create no resource."
  }

  assert {
    condition     = length(output.contract) == 0 && output.api_url == null && output.host_instance_id == null
    error_message = "A disabled stack publishes no contract, no API and no host."
  }
}

# Prod waits disabled until real users need it. Sentry projects and the preview API origin cost nothing and serve
# staging and previews meanwhile, so they sit outside the gate.
run "disabled_prod_keeps_only_telemetry_and_preview_origin" {
  command = plan

  variables {
    enabled = false
  }

  assert {
    condition = (
      length(module.kms) + length(module.network) + length(module.database) + length(module.storage) +
      length(module.keystore) + length(module.secrets) + length(module.host) + length(module.dns) +
      length(module.temporal) + length(module.security) + length(module.restore_testing) == 0
    )
    error_message = "Disabled prod must create nothing in AWS, Cloudflare or Temporal Cloud."
  }

  assert {
    condition     = length(module.telemetry) == 1 && keys(vercel_project_environment_variable.api_origin) == ["preview"] && keys(vercel_project_environment_variable.otel_traces_endpoint) == ["preview"]
    error_message = "Disabled prod must still own the Sentry projects and the preview API origin and traces endpoint."
  }

  assert {
    condition     = sort(keys(vercel_project_environment_variable.sentry_dsn)) == tolist(["preview", "production"])
    error_message = "Disabled prod still gives both targets the web's Sentry DSN: the projects sit outside the gate."
  }

  assert {
    condition     = length(aws_ssm_parameter.this) == 0 && length(output.contract) == 0 && output.api_url == null
    error_message = "Disabled prod publishes no contract."
  }
}

run "rejects_unknown_env_dev" {
  command = plan

  variables {
    env = "dev"
  }

  expect_failures = [var.env]
}

run "rejects_unknown_env_preview" {
  command = plan

  variables {
    env = "preview"
  }

  expect_failures = [var.env]
}

run "vercel_targets_prod" {
  command = plan

  assert {
    condition     = sort(keys(vercel_project_environment_variable.api_origin)) == tolist(["preview", "production"])
    error_message = "Prod sets API_ORIGIN for production and preview."
  }

  assert {
    condition = (
      nonsensitive(vercel_project_environment_variable.api_origin["production"].value) == "https://api.sereno.finance" &&
      tolist(vercel_project_environment_variable.api_origin["production"].target) == tolist(["production"])
    )
    error_message = "Production deployments call https://api.sereno.finance."
  }

  assert {
    condition = (
      nonsensitive(vercel_project_environment_variable.api_origin["preview"].value) == "https://api.staging.sereno.finance" &&
      tolist(vercel_project_environment_variable.api_origin["preview"].target) == tolist(["preview"])
    )
    error_message = "Preview deployments call https://api.staging.sereno.finance."
  }

  assert {
    condition     = alltrue([for v in vercel_project_environment_variable.api_origin : v.key == "API_ORIGIN" && !v.sensitive && v.project_id == var.vercel_project_id && v.team_id == var.vercel_team_id])
    error_message = "API_ORIGIN is a public, non-sensitive value on the configured project."
  }

  assert {
    condition = (
      sort(keys(vercel_project_environment_variable.otel_traces_endpoint)) == tolist(["preview", "production"]) &&
      nonsensitive(vercel_project_environment_variable.otel_traces_endpoint["production"].value) == "https://otel.sereno.finance/v1/traces" &&
      tolist(vercel_project_environment_variable.otel_traces_endpoint["production"].target) == tolist(["production"]) &&
      nonsensitive(vercel_project_environment_variable.otel_traces_endpoint["preview"].value) == "https://otel.staging.sereno.finance/v1/traces" &&
      tolist(vercel_project_environment_variable.otel_traces_endpoint["preview"].target) == tolist(["preview"])
    )
    error_message = "Production deployments send traces to otel.sereno.finance and previews to otel.staging.sereno.finance."
  }

  assert {
    condition     = alltrue([for v in vercel_project_environment_variable.otel_traces_endpoint : v.key == "OTEL_EXPORTER_OTLP_TRACES_ENDPOINT" && !v.sensitive && v.project_id == var.vercel_project_id && v.team_id == var.vercel_team_id])
    error_message = "The traces endpoint is a public, non-sensitive value on the configured project; its token is set outside Terraform."
  }

  assert {
    condition = (
      sort(keys(vercel_project_environment_variable.sentry_dsn)) == tolist(["preview", "production"]) &&
      alltrue([for target, v in vercel_project_environment_variable.sentry_dsn : tolist(v.target) == tolist([target])])
    )
    error_message = "Production and preview deployments both report errors to the web's Sentry project."
  }

  assert {
    condition     = alltrue([for v in vercel_project_environment_variable.sentry_dsn : v.key == "NEXT_PUBLIC_SENTRY_DSN" && !v.sensitive && v.project_id == var.vercel_project_id && v.team_id == var.vercel_team_id])
    error_message = "The web's Sentry DSN is a public, non-sensitive value on the configured project; the source-map upload token is set outside Terraform."
  }
}

run "vercel_targets_staging" {
  command = plan

  variables {
    env                  = "staging"
    cidr                 = "10.20.0.0/16"
    break_glass_role_arn = null
    vercel_team_id       = null
    vercel_project_id    = null
    sentry_organization  = null
    sentry_team          = null
    sentry_dsns = {
      api    = "https://0123456789abcdef0123456789abcdef@o1.ingest.us.sentry.io/1"
      worker = "https://0123456789abcdef0123456789abcdef@o1.ingest.us.sentry.io/2"
      web    = "https://0123456789abcdef0123456789abcdef@o1.ingest.us.sentry.io/3"
    }
    temporal = {
      namespace          = "sereno-staging.abcde"
      address            = "us-east-1.aws.api.temporal.io:7233"
      service_account_id = "d6f8a1b2c3d44e5f8a9b0c1d2e3f4a5b"
    }
  }

  assert {
    condition     = length(vercel_project_environment_variable.api_origin) == 0 && length(vercel_project_environment_variable.otel_traces_endpoint) == 0 && length(vercel_project_environment_variable.sentry_dsn) == 0
    error_message = "Staging sets no Vercel variable; prod owns both targets."
  }
}

run "staging_requires_the_persistent_namespace" {
  command = plan

  variables {
    env                  = "staging"
    cidr                 = "10.20.0.0/16"
    break_glass_role_arn = null
    vercel_team_id       = null
    vercel_project_id    = null
    sentry_organization  = null
    sentry_team          = null
    sentry_dsns = {
      api    = "https://0123456789abcdef0123456789abcdef@o1.ingest.us.sentry.io/1"
      worker = "https://0123456789abcdef0123456789abcdef@o1.ingest.us.sentry.io/2"
      web    = "https://0123456789abcdef0123456789abcdef@o1.ingest.us.sentry.io/3"
    }
    temporal = null
  }

  expect_failures = [var.temporal]
}

# A regional recovery drill needs a staging session whose keys, documents, backups and secrets reach the
# recovery region; multi_region is set when a key is created, so the session asks for it at up.
run "staging_drill_session_replicates" {
  command = plan

  variables {
    env                  = "staging"
    replicate            = true
    cidr                 = "10.20.0.0/16"
    break_glass_role_arn = null
    vercel_team_id       = null
    vercel_project_id    = null
    sentry_organization  = null
    sentry_team          = null
    sentry_dsns = {
      api    = "https://0123456789abcdef0123456789abcdef@o1.ingest.us.sentry.io/1"
      worker = "https://0123456789abcdef0123456789abcdef@o1.ingest.us.sentry.io/2"
      web    = "https://0123456789abcdef0123456789abcdef@o1.ingest.us.sentry.io/3"
    }
    temporal = {
      namespace          = "sereno-staging.abcde"
      address            = "us-east-1.aws.api.temporal.io:7233"
      service_account_id = "d6f8a1b2c3d44e5f8a9b0c1d2e3f4a5b"
    }
    temporal_rotator_secret_arn = "arn:aws:secretsmanager:us-east-1:111111111111:secret:sereno/staging/temporal/rotator-api-key-AbCdEf"
  }

  assert {
    condition     = sort(keys(module.kms[0].replica_key_arns)) == tolist(["db", "keystore", "objects"])
    error_message = "A drill session replicates the db, objects and keystore keys."
  }

  assert {
    condition     = module.secrets[0].replica_region == "us-east-2"
    error_message = "A drill session replicates its secrets to the recovery region."
  }

  assert {
    condition     = alltrue([for bounds in values(module.backup[0].lock_retention_days) : bounds == null])
    error_message = "Staging copies to the recovery region but never locks a vault."
  }
}

run "staging_replicates_nothing_by_default" {
  command = plan

  variables {
    env                  = "staging"
    cidr                 = "10.20.0.0/16"
    break_glass_role_arn = null
    vercel_team_id       = null
    vercel_project_id    = null
    sentry_organization  = null
    sentry_team          = null
    sentry_dsns = {
      api    = "https://0123456789abcdef0123456789abcdef@o1.ingest.us.sentry.io/1"
      worker = "https://0123456789abcdef0123456789abcdef@o1.ingest.us.sentry.io/2"
      web    = "https://0123456789abcdef0123456789abcdef@o1.ingest.us.sentry.io/3"
    }
    temporal = {
      namespace          = "sereno-staging.abcde"
      address            = "us-east-1.aws.api.temporal.io:7233"
      service_account_id = "d6f8a1b2c3d44e5f8a9b0c1d2e3f4a5b"
    }
    temporal_rotator_secret_arn = "arn:aws:secretsmanager:us-east-1:111111111111:secret:sereno/staging/temporal/rotator-api-key-AbCdEf"
  }

  assert {
    condition     = module.secrets[0].replica_region == null && length(module.kms[0].replica_key_arns) == 0
    error_message = "An ordinary staging session stays in one region."
  }
}
