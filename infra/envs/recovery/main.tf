# Brings an environment back in the recovery region from what already lives there: the copy of its database in
# sereno-<environment>-recovery, its key store restored from the copy beside it, the replicas of its keys and
# secrets, and the replica of its documents bucket. The hostnames move to the new host. With one zone and no
# global database, this restores the last copy (RPO up to a day when the primary region is lost); the procedure
# and the drill that measures it are in infra/README.md and scripts/recovery/region-drill.sh.

locals {
  account_id = data.aws_caller_identity.current.account_id
  # IAM names are global and the primary stack may still exist, so this stack's resources carry its own name.
  stack  = "${var.environment}-recovery"
  az     = "${var.region}a"
  db_azs = ["${var.region}a", "${var.region}b"]

  # The replica bootstrap keeps of the artifacts bucket: releases and the host's files, without us-east-1.
  artifacts_bucket_name = coalesce(var.artifacts_bucket_name, "sereno-artifacts-recovery-${local.account_id}")
  artifacts_region      = coalesce(var.artifacts_region, var.region)
  documents_bucket      = "sereno-${var.environment}-documents-recovery-${local.account_id}"

  # The secrets module's set; every one has a replica here (replica_region).
  secret_keys = toset([
    "temporal/api-key",
    "temporal/codec-key",
    "whatsapp/system-user-token",
    "whatsapp/app-secret",
    "grafana/tokens",
    "telemetry/keys",
    "telemetry/user-hash-key",
  ])
  secret_arns      = { for key, secret in data.aws_secretsmanager_secret.host : key => secret.arn }
  replica_key_arns = { for purpose, alias in data.aws_kms_alias.replica : purpose => alias.target_key_arn }

  # The platform module's contract, with the replicas in place of the primaries.
  service_env = merge(
    {
      SERENO_ENV                        = var.environment
      DOCUMENTS_BUCKET                  = local.documents_bucket
      OBJECT_PREFIX                     = "${var.environment}/"
      TEMPORAL_API_KEY_SECRET_ID        = "sereno/${var.environment}/temporal/api-key"
      TEMPORAL_CODEC_KEY_SECRET_ID      = "sereno/${var.environment}/temporal/codec-key"
      TELEMETRY_USER_HASH_KEY_SECRET_ID = "sereno/${var.environment}/telemetry/user-hash-key"
      OTEL_EXPORTER_OTLP_ENDPOINT       = "http://127.0.0.1:4317"
    },
    var.temporal == null ? {} : {
      TEMPORAL_ADDRESS   = var.temporal.address
      TEMPORAL_NAMESPACE = var.temporal.namespace
    },
    { for service, dsn in var.sentry_dsns : "SENTRY_DSN_${upper(service)}" => dsn if contains(["api", "worker"], service) },
  )
}

provider "aws" {
  region = var.region

  dynamic "assume_role" {
    for_each = var.assume_role_arn == null ? [] : [var.assume_role_arn]

    content {
      role_arn = assume_role.value
    }
  }

  default_tags {
    tags = {
      project = "sereno"
      env     = var.environment
    }
  }

  ignore_tags {
    keys = ["expires-at", "sereno:expires-at"]
  }
}

provider "cloudflare" {}

data "aws_caller_identity" "current" {}

data "aws_kms_alias" "replica" {
  for_each = toset(["db", "objects", "keystore"])

  name = "alias/sereno/${each.key}"
}

data "aws_s3_bucket" "documents" {
  bucket = local.documents_bucket
}

data "aws_secretsmanager_secret" "host" {
  for_each = local.secret_keys

  name = "sereno/${var.environment}/${each.key}"
}

module "network" {
  source = "../../modules/network"

  env    = var.environment
  stack  = local.stack
  cidr   = var.cidr
  az     = local.az
  db_azs = local.db_azs
}

module "database" {
  source = "../../modules/database"

  env                         = var.environment
  stack                       = local.stack
  subnet_ids                  = module.network.db_subnet_ids
  security_group_id           = module.network.db_security_group_id
  az                          = module.network.az
  kms_key_arn                 = local.replica_key_arns["db"]
  restore_from_recovery_point = var.recovery_point_arn
}

# AWS Backup restores the key store copy into sereno-keystore before this apply (infra/README.md); Terraform then
# owns it as the primary region's stack owns its table.
import {
  to = module.keystore.aws_dynamodb_table.keystore
  id = "sereno-keystore"
}

module "keystore" {
  source = "../../modules/keystore"

  env         = var.environment
  kms_key_arn = local.replica_key_arns["keystore"]
}

module "host" {
  source = "../../modules/host"

  env                   = var.environment
  stack                 = local.stack
  stop_at_expiry        = var.environment == "staging"
  service_env           = local.service_env
  subnet_id             = module.network.public_subnet_id
  security_group_id     = module.network.host_security_group_id
  az                    = module.network.az
  db_resource_id        = module.database.resource_id
  db_endpoint           = module.database.endpoint
  db_port               = module.database.port
  db_name               = module.database.db_name
  bucket_arns           = { documents = data.aws_s3_bucket.documents.arn }
  artifacts_bucket_name = local.artifacts_bucket_name
  artifacts_bucket_arn  = "arn:aws:s3:::${local.artifacts_bucket_name}"
  artifacts_region      = local.artifacts_region
  kms_key_arns          = local.replica_key_arns
  keystore_table_arn    = module.keystore.table_arn
  secret_arns           = local.secret_arns
  grafana_otlp_endpoint = var.grafana_otlp_endpoint
  grafana_instance_id   = var.grafana_instance_id
  grafana_url           = var.grafana_url
  hostnames             = module.dns.hostnames
}

# The environment's own hostnames: the primary stack's records must be gone first (infra/README.md).
module "dns" {
  source = "../../modules/dns"

  zone_id              = var.cloudflare_zone_id
  stack                = var.environment
  ipv4                 = module.host.public_ip
  manage_zone_settings = false
}

# The primary region's copy lives in bootstrap's region; sereno-deploy reads the one in the host's region.
resource "aws_ssm_parameter" "release_signing_public_key" {
  #checkov:skip=CKV2_AWS_34:A public key, not a secret
  name           = "/sereno/${var.environment}/release-signing/public-key"
  type           = "String"
  tier           = "Standard"
  insecure_value = var.release_signing_public_key

  tags = {
    component = "host"
  }
}

output "region" {
  description = "Region the environment was recovered in."
  value       = var.region
}

output "host_instance_id" {
  description = "Recovery host's instance id, the target of SSM commands in the recovery region."
  value       = module.host.instance_id
}

output "host_public_ip" {
  description = "Elastic IP of the recovery host, where the environment's hostnames now point."
  value       = module.host.public_ip
}

output "api_url" {
  description = "Public URL of the recovered API."
  value       = "https://${module.dns.api_domain}"
}

output "database_instance_arn" {
  description = "Restored database instance."
  value       = module.database.instance_arn
}
