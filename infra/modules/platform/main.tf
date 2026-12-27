locals {
  is_prod = var.env == "prod"
  stack   = var.env
  # Prod always reaches the recovery region; a staging session does when it runs a regional recovery drill.
  replicate = local.is_prod || var.replicate

  # Everything that costs money or holds data waits for enabled; detection and alarms run only in prod.
  instances      = var.enabled ? 1 : 0
  prod_instances = var.enabled && local.is_prod ? 1 : 0

  artifacts_bucket_arn = "arn:aws:s3:::${var.artifacts_bucket_name}"
  sentry_dsns          = local.is_prod ? one(module.telemetry[*].sentry_dsns) : var.sentry_dsns
  temporal = local.is_prod ? {
    namespace          = one(module.temporal[*].namespace)
    address            = one(module.temporal[*].address)
    service_account_id = one(module.temporal[*].service_account_id)
  } : var.temporal

  # Values only, never secrets: services read secrets from Secrets Manager by name and re-read them at least hourly.
  service_env = var.enabled ? {
    SERENO_ENV                        = var.env
    DOCUMENTS_BUCKET                  = module.storage[0].bucket_names["documents"]
    OBJECT_PREFIX                     = "${local.stack}/"
    TEMPORAL_ADDRESS                  = local.temporal.address
    TEMPORAL_NAMESPACE                = local.temporal.namespace
    TEMPORAL_API_KEY_SECRET_ID        = module.secrets[0].secret_names["temporal/api-key"]
    TEMPORAL_CODEC_KEY_SECRET_ID      = module.secrets[0].secret_names["temporal/codec-key"]
    TELEMETRY_USER_HASH_KEY_SECRET_ID = module.secrets[0].secret_names["telemetry/user-hash-key"]
    SENTRY_DSN_API                    = local.sentry_dsns["api"]
    SENTRY_DSN_WORKER                 = local.sentry_dsns["worker"]
    OTEL_EXPORTER_OTLP_ENDPOINT       = "http://127.0.0.1:4317"
  } : {}

  # The contract other roots read from /sereno/<stack>/<key>.
  string_lists = ["network/db_subnet_ids"]
  contract = var.enabled ? {
    "network/vpc_id"                 = module.network[0].vpc_id
    "network/public_subnet_id"       = module.network[0].public_subnet_id
    "network/db_subnet_ids"          = join(",", module.network[0].db_subnet_ids)
    "network/host_security_group_id" = module.network[0].host_security_group_id
    "database/instance_arn"          = module.database[0].instance_arn
    "database/resource_id"           = module.database[0].resource_id
    "database/endpoint"              = module.database[0].endpoint
    "database/port"                  = tostring(module.database[0].port)
    "database/master_secret_arn"     = module.database[0].master_secret_arn
    "storage/documents_bucket"       = module.storage[0].bucket_names["documents"]
    "storage/artifacts_bucket"       = var.artifacts_bucket_name
    "kms/db_key_arn"                 = module.kms[0].key_arns["db"]
    "kms/objects_key_arn"            = module.kms[0].key_arns["objects"]
    "kms/keystore_key_arn"           = module.kms[0].key_arns["keystore"]
    "kms/enclave_key_arn"            = module.kms[0].key_arns["enclave"]
    "keystore/table_name"            = module.keystore[0].table_name
    "keystore/table_arn"             = module.keystore[0].table_arn
    "host/instance_id"               = module.host[0].instance_id
    "host/public_ip"                 = module.host[0].public_ip
    "host/role_arn"                  = module.host[0].role_arn
    "dns/api_domain"                 = module.dns[0].api_domain
    "temporal/namespace"             = local.temporal.namespace
    "temporal/address"               = local.temporal.address
    "temporal/service_account_id"    = local.temporal.service_account_id
    "telemetry/sentry_dsn/api"       = local.sentry_dsns["api"]
    "telemetry/sentry_dsn/worker"    = local.sentry_dsns["worker"]
    "telemetry/sentry_dsn/web"       = local.sentry_dsns["web"]
  } : {}

  # Prod owns the web project's API_ORIGIN for both targets; previews reach staging while it is up.
  api_origins = local.is_prod ? merge(
    { preview = "https://api.staging.sereno.finance" },
    var.enabled ? { production = "https://${module.dns[0].api_domain}" } : {},
  ) : {}

  # The web exports its traces straight to the stack's Collector (no Vercel trace drain); the bearer token
  # (OTEL_EXPORTER_OTLP_HEADERS) is a sensitive variable set with the Vercel CLI, outside the state.
  otel_traces_endpoints = local.is_prod ? merge(
    { preview = "https://otel.staging.sereno.finance/v1/traces" },
    var.enabled ? { production = "https://${one([for h in module.dns[0].hostnames : h if startswith(h, "otel.")])}/v1/traces" } : {},
  ) : {}

  # Both targets report to the web's Sentry project, which exists while prod is disabled; the SDK's environment tells
  # them apart. The source-map upload token (SENTRY_AUTH_TOKEN) is a sensitive variable set with the Vercel CLI.
  sentry_dsn_targets = local.is_prod ? toset(["preview", "production"]) : toset([])
}

module "kms" {
  source = "../kms"
  count  = local.instances

  providers = {
    aws          = aws
    aws.recovery = aws.recovery
  }

  env                  = var.env
  break_glass_role_arn = var.break_glass_role_arn
  replicate            = local.replicate
}

module "network" {
  source = "../network"
  count  = local.instances

  env   = var.env
  stack = local.stack
  cidr  = var.cidr
}

module "database" {
  source = "../database"
  count  = local.instances

  env               = var.env
  stack             = local.stack
  subnet_ids        = module.network[0].db_subnet_ids
  security_group_id = module.network[0].db_security_group_id
  az                = module.network[0].az
  kms_key_arn       = module.kms[0].key_arns["db"]
}

module "storage" {
  source = "../storage"
  count  = local.instances

  providers = {
    aws          = aws
    aws.recovery = aws.recovery
  }

  env                  = var.env
  stack                = local.stack
  kms_key_arn          = module.kms[0].key_arns["objects"]
  replicate            = local.replicate
  recovery_kms_key_arn = lookup(module.kms[0].replica_key_arns, "objects", null)
}

module "keystore" {
  source = "../keystore"
  count  = local.instances

  env         = var.env
  kms_key_arn = module.kms[0].key_arns["keystore"]
}

# Copies reach the recovery region where its keys do; only prod locks its vaults (irreversible after 3 days).
module "backup" {
  source = "../backup"
  count  = local.instances

  providers = {
    aws          = aws
    aws.recovery = aws.recovery
  }

  env                  = var.env
  db_instance_arn      = module.database[0].instance_arn
  keystore_table_arn   = module.keystore[0].table_arn
  kms_key_arn          = module.kms[0].key_arns["db"]
  replicate            = local.replicate
  recovery_kms_key_arn = lookup(module.kms[0].replica_key_arns, "db", null)
  lock                 = local.is_prod
  copy_retention_days  = local.is_prod ? 35 : 1
}

# A monthly restore test in prod, validated on the host (RPO and RTO against their budgets); staging restores on demand.
module "restore_testing" {
  source = "../restore-testing"
  count  = local.prod_instances

  env                  = var.env
  vault_arn            = module.backup[0].vault_arn
  db_instance_arn      = module.database[0].instance_arn
  db_subnet_group_name = module.database[0].subnet_group_name
  db_security_group_id = module.network[0].db_security_group_id
  host_instance_id     = module.host[0].instance_id
}

# Staging's namespace is created once by infra/envs/staging-temporal and outlives every session.
module "temporal" {
  source = "../temporal"
  count  = local.prod_instances

  env   = var.env
  stack = local.stack
}

module "secrets" {
  source = "../secrets"
  count  = local.instances

  env                         = var.env
  stack                       = local.stack
  rotation_lambda_zip         = var.rotation_lambda_zip
  temporal_service_account_id = local.temporal.service_account_id
  temporal_rotator_secret_arn = var.temporal_rotator_secret_arn
  replica_region              = local.replicate ? data.aws_region.recovery.region : null
}

data "aws_region" "recovery" {
  provider = aws.recovery
}

module "host" {
  source = "../host"
  count  = local.instances

  env                   = var.env
  stack                 = local.stack
  stop_at_expiry        = !local.is_prod
  service_env           = local.service_env
  subnet_id             = module.network[0].public_subnet_id
  security_group_id     = module.network[0].host_security_group_id
  az                    = module.network[0].az
  db_resource_id        = module.database[0].resource_id
  db_endpoint           = module.database[0].endpoint
  db_port               = module.database[0].port
  db_name               = module.database[0].db_name
  bucket_arns           = module.storage[0].bucket_arns
  artifacts_bucket_name = var.artifacts_bucket_name
  artifacts_bucket_arn  = local.artifacts_bucket_arn
  kms_key_arns          = module.kms[0].key_arns
  keystore_table_arn    = module.keystore[0].table_arn
  secret_arns           = module.secrets[0].secret_arns
  grafana_otlp_endpoint = var.grafana_otlp_endpoint
  grafana_instance_id   = var.grafana_instance_id
  grafana_url           = var.grafana_url
  hostnames             = module.dns[0].hostnames
}

# The hostnames come from the stack, not from the records, so host and dns do not form a cycle.
module "dns" {
  source = "../dns"
  count  = local.instances

  zone_id              = var.cloudflare_zone_id
  stack                = local.stack
  ipv4                 = module.host[0].public_ip
  manage_zone_settings = local.is_prod
}

module "security" {
  source = "../security"
  count  = local.prod_instances

  stack = local.stack
}

# One project per service serves every stack; prod owns them so they exist before any stack is enabled.
module "telemetry" {
  source = "../telemetry"
  count  = local.is_prod ? 1 : 0

  sentry_organization = var.sentry_organization
  sentry_team         = var.sentry_team
}

resource "aws_ssm_parameter" "this" {
  #checkov:skip=CKV2_AWS_34:The contract holds identifiers and public DSNs, never secrets; SecureString would make every reader need kms:Decrypt
  for_each = local.contract

  name           = "/sereno/${local.stack}/${each.key}"
  type           = contains(local.string_lists, each.key) ? "StringList" : "String"
  tier           = "Standard"
  insecure_value = each.value

  tags = {
    component = "platform"
  }
}

resource "vercel_project_environment_variable" "api_origin" {
  for_each = local.api_origins

  team_id    = var.vercel_team_id
  project_id = var.vercel_project_id
  key        = "API_ORIGIN"
  value      = each.value
  target     = [each.key]
  sensitive  = false
  comment    = "Sereno API the ${each.key} deployments call; managed by Terraform"
}

resource "vercel_project_environment_variable" "otel_traces_endpoint" {
  for_each = local.otel_traces_endpoints

  team_id    = var.vercel_team_id
  project_id = var.vercel_project_id
  key        = "OTEL_EXPORTER_OTLP_TRACES_ENDPOINT"
  value      = each.value
  target     = [each.key]
  sensitive  = false
  comment    = "Collector the ${each.key} deployments send traces to; managed by Terraform"
}

# Sentry documents the DSN as public (https://docs.sentry.io/concepts/key-terms/dsn-explainer/); the browser SDK reads
# it at build time.
resource "vercel_project_environment_variable" "sentry_dsn" {
  for_each = local.sentry_dsn_targets

  team_id    = var.vercel_team_id
  project_id = var.vercel_project_id
  key        = "NEXT_PUBLIC_SENTRY_DSN"
  value      = local.sentry_dsns["web"]
  target     = [each.key]
  sensitive  = false
  comment    = "Sentry project the ${each.key} deployments report errors to; managed by Terraform"
}

# IAM database authentication uses 300 to 1,000 MiB of the 2 GiB of a db.t4g.small (ADR 0006). Grafana reads no CloudWatch
# metrics, so this alarm is the memory watch. Settings from AWS's recommended FreeableMemory alarm:
# https://docs.aws.amazon.com/AmazonCloudWatch/latest/monitoring/Best_Practice_Recommended_Alarms_AWS_Services.html
resource "aws_sns_topic" "alerts" {
  #checkov:skip=CKV_AWS_26:CloudWatch alarms cannot publish to a topic encrypted with the AWS managed SNS key, and the messages carry only alarm names and metric values
  count = local.prod_instances

  name = "sereno-${local.stack}-alerts"

  tags = {
    component = "platform"
  }
}

resource "aws_sns_topic_subscription" "alerts_email" {
  count = local.prod_instances

  topic_arn = aws_sns_topic.alerts[0].arn
  protocol  = "email"
  endpoint  = var.alert_email
}

resource "aws_cloudwatch_metric_alarm" "db_freeable_memory" {
  count = local.prod_instances

  alarm_name          = "sereno-${local.stack}-db-freeable-memory"
  alarm_description   = "Database freeable memory below 384 MiB of 2 GiB for 15 minutes"
  namespace           = "AWS/RDS"
  metric_name         = "FreeableMemory"
  dimensions          = { DBInstanceIdentifier = module.database[0].identifier }
  statistic           = "Average"
  period              = 60
  evaluation_periods  = 15
  datapoints_to_alarm = 15
  comparison_operator = "LessThanThreshold"
  # The migration drill leaves 550 MB at its lowest (ADR 0003).
  threshold     = 402653184
  alarm_actions = [aws_sns_topic.alerts[0].arn]
  ok_actions    = [aws_sns_topic.alerts[0].arn]

  tags = {
    component = "platform"
  }
}
