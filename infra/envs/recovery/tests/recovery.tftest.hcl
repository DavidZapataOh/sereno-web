mock_provider "aws" {
  override_during = plan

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

  mock_data "aws_ssm_parameter" {
    defaults = {
      insecure_value = "ami-0123456789abcdef0"
    }
  }

  mock_resource "aws_eip" {
    defaults = {
      public_ip = "203.0.113.20"
    }
  }
}

mock_provider "cloudflare" {}

# Replica keys keep their primary's id in the recovery region.
override_data {
  target          = data.aws_kms_alias.replica["db"]
  override_during = plan
  values = {
    target_key_arn = "arn:aws:kms:us-east-2:111111111111:key/mrk-db0123456789abcdef0123456789ab"
  }
}

override_data {
  target          = data.aws_kms_alias.replica["objects"]
  override_during = plan
  values = {
    target_key_arn = "arn:aws:kms:us-east-2:111111111111:key/mrk-ob0123456789abcdef0123456789ab"
  }
}

override_data {
  target          = data.aws_kms_alias.replica["keystore"]
  override_during = plan
  values = {
    target_key_arn = "arn:aws:kms:us-east-2:111111111111:key/mrk-ks0123456789abcdef0123456789ab"
  }
}

override_data {
  target          = data.aws_s3_bucket.documents
  override_during = plan
  values = {
    arn = "arn:aws:s3:::sereno-staging-documents-recovery-111111111111"
  }
}

override_data {
  target          = data.aws_secretsmanager_secret.host
  override_during = plan
  values = {
    arn = "arn:aws:secretsmanager:us-east-2:111111111111:secret:sereno/staging/replica-AbCdEf"
  }
}

# The key store table is imported, which mock providers cannot do: it stands as AWS Backup restored it.
override_resource {
  target          = module.keystore.aws_dynamodb_table.keystore
  override_during = plan
  values = {
    name = "sereno-keystore"
    arn  = "arn:aws:dynamodb:us-east-2:111111111111:table/sereno-keystore"
  }
}

variables {
  environment                = "staging"
  recovery_point_arn         = "arn:aws:rds:us-east-2:111111111111:snapshot:awsbackup:copyjob-0a1b2c3d-4e5f-6789-abcd-ef0123456789"
  cloudflare_zone_id         = "0123456789abcdef0123456789abcdef"
  release_signing_public_key = "-----BEGIN PUBLIC KEY-----\nMFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAE\n-----END PUBLIC KEY-----\n"
  grafana_otlp_endpoint      = "https://otlp-gateway-prod-us-east-6.grafana.net/otlp"
  grafana_instance_id        = "1928803"
  grafana_url                = "https://shorthaddock1971.grafana.net"
}

run "recovery_restores_in_us_east_2_with_replica_key" {
  command = plan

  assert {
    condition     = module.database.kms_key_arn == data.aws_kms_alias.replica["db"].target_key_arn && provider::aws::arn_parse(module.database.kms_key_arn).region == "us-east-2"
    error_message = "The database must be encrypted with the db key's replica in the recovery region."
  }

  assert {
    condition     = module.database.restored_from == var.recovery_point_arn
    error_message = "The database must be restored from the recovery point copied to the recovery region."
  }

  assert {
    condition     = module.network.az == "us-east-2a" && output.region == "us-east-2"
    error_message = "Network, database and host must sit in the recovery region's zones."
  }

  # IAM is global and the primary stack may still exist, so the recovery stack's names must differ.
  assert {
    condition     = module.database.identifier == "sereno-staging-recovery"
    error_message = "The recovery stack's resources are named sereno-<env>-recovery."
  }
}

run "the_api_serves_the_env_hostnames_from_replicated_data" {
  command = plan

  assert {
    condition     = module.dns.api_domain == "api.staging.sereno.finance" && output.api_url == "https://api.staging.sereno.finance"
    error_message = "The recovery host answers on the environment's own hostnames."
  }

  assert {
    condition = (
      local.service_env["SERENO_ENV"] == "staging" &&
      local.service_env["DOCUMENTS_BUCKET"] == "sereno-staging-documents-recovery-111111111111" &&
      local.service_env["OBJECT_PREFIX"] == "staging/" &&
      local.service_env["TELEMETRY_USER_HASH_KEY_SECRET_ID"] == "sereno/staging/telemetry/user-hash-key"
    )
    error_message = "The API uses the documents replica and reads the environment's secrets by name, from their replicas."
  }

  assert {
    condition     = alltrue([for arn in values(local.secret_arns) : startswith(arn, "arn:aws:secretsmanager:us-east-2:")])
    error_message = "The host reads the secrets' replicas in its own region."
  }

  assert {
    condition     = module.keystore.table_name == "sereno-keystore"
    error_message = "The API reads branch keys from the restored key store table."
  }
}

run "release_key_reaches_the_recovery_region" {
  command = plan

  assert {
    condition     = aws_ssm_parameter.release_signing_public_key.name == "/sereno/staging/release-signing/public-key" && aws_ssm_parameter.release_signing_public_key.insecure_value == var.release_signing_public_key
    error_message = "The host verifies releases against the public key published in its own region."
  }
}

# us-east-1 is lost: the host installs releases from the artifacts replica and its files go there too.
run "the_host_reads_and_writes_the_artifacts_replica" {
  command = plan

  assert {
    condition     = module.host.artifacts == { bucket = "sereno-artifacts-recovery-111111111111", region = "us-east-2" }
    error_message = "The recovery host's files go to the artifacts replica in us-east-2, where it also reads releases."
  }
}

# The zones come from the region asked for, not from a fixed list; the modules check them against the provider's.
run "zones_follow_the_recovery_region" {
  command = plan

  variables {
    region             = "us-west-2"
    recovery_point_arn = "arn:aws:rds:us-west-2:111111111111:snapshot:awsbackup:copyjob-0a1b2c3d-4e5f-6789-abcd-ef0123456789"
  }

  override_data {
    target          = module.network.data.aws_region.current
    override_during = plan
    values = {
      region = "us-west-2"
    }
  }

  override_data {
    target          = module.host.data.aws_region.current
    override_during = plan
    values = {
      region = "us-west-2"
    }
  }

  assert {
    condition     = module.network.az == "us-west-2a" && output.region == "us-west-2" && module.host.artifacts.region == "us-west-2"
    error_message = "The network, the host and its files follow var.region."
  }
}

run "rejects_a_point_outside_the_recovery_region" {
  command = plan

  variables {
    recovery_point_arn = "arn:aws:rds:us-east-1:111111111111:snapshot:awsbackup:job-0a1b2c3d-4e5f-6789-abcd-ef0123456789"
  }

  expect_failures = [var.recovery_point_arn]
}

run "rejects_the_primary_region" {
  command = plan

  variables {
    region = "us-east-1"
  }

  expect_failures = [var.region]
}
