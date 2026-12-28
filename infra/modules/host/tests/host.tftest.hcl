# Computed ids get fixed values at plan time so the tests can compare them.
mock_provider "aws" {
  override_during = plan

  mock_resource "aws_instance" {
    defaults = {
      id = "i-0123456789abcdef0"
      # Computed when unset; null here so the test sees only a key the module itself sets.
      key_name = null
    }
  }

  mock_resource "aws_eip" {
    defaults = {
      id            = "eipalloc-0123456789abcdef0"
      allocation_id = "eipalloc-0123456789abcdef0"
      public_ip     = "203.0.113.10"
    }
  }

  mock_resource "aws_iam_role" {
    defaults = {
      arn = "arn:aws:iam::111111111111:role/sereno-staging-host"
    }
  }

  mock_data "aws_ssm_parameter" {
    defaults = {
      insecure_value = "ami-0123456789abcdef0"
    }
  }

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

variables {
  env               = "staging"
  stack             = "staging"
  subnet_id         = "subnet-0123456789abcdef0"
  security_group_id = "sg-0123456789abcdef0"
  az                = "us-east-1a"
  db_resource_id    = "db-ABCDEFGHIJKLMNOPQRSTUVWXYZ"
  db_endpoint       = "sereno-staging.abcdefghijkl.us-east-1.rds.amazonaws.com"
  db_port           = 5432
  db_name           = "sereno"
  bucket_arns = {
    documents = "arn:aws:s3:::sereno-staging-documents-111111111111"
  }
  artifacts_bucket_name = "sereno-artifacts-111111111111"
  artifacts_bucket_arn  = "arn:aws:s3:::sereno-artifacts-111111111111"
  kms_key_arns = {
    db       = "arn:aws:kms:us-east-1:111111111111:key/11111111-1111-1111-1111-111111111111"
    objects  = "arn:aws:kms:us-east-1:111111111111:key/22222222-2222-2222-2222-222222222222"
    keystore = "arn:aws:kms:us-east-1:111111111111:key/33333333-3333-3333-3333-333333333333"
  }
  keystore_table_arn = "arn:aws:dynamodb:us-east-1:111111111111:table/sereno-keystore"
  secret_arns = {
    "temporal/api-key"           = "arn:aws:secretsmanager:us-east-1:111111111111:secret:sereno/staging/temporal/api-key-AbCdEf"
    "temporal/codec-key"         = "arn:aws:secretsmanager:us-east-1:111111111111:secret:sereno/staging/temporal/codec-key-AbCdEf"
    "whatsapp/system-user-token" = "arn:aws:secretsmanager:us-east-1:111111111111:secret:sereno/staging/whatsapp/system-user-token-AbCdEf"
    "whatsapp/app-secret"        = "arn:aws:secretsmanager:us-east-1:111111111111:secret:sereno/staging/whatsapp/app-secret-AbCdEf"
    "grafana/tokens"             = "arn:aws:secretsmanager:us-east-1:111111111111:secret:sereno/staging/grafana/tokens-AbCdEf"
    "telemetry/keys"             = "arn:aws:secretsmanager:us-east-1:111111111111:secret:sereno/staging/telemetry/keys-AbCdEf"
    "telemetry/user-hash-key"    = "arn:aws:secretsmanager:us-east-1:111111111111:secret:sereno/staging/telemetry/user-hash-key-AbCdEf"
  }
  grafana_otlp_endpoint = "https://otlp-gateway-prod-us-east-6.grafana.net/otlp"
  grafana_instance_id   = "1928803"
  grafana_url           = "https://shorthaddock1971.grafana.net"
  hostnames             = ["api.staging.sereno.finance", "auth.staging.sereno.finance", "mcp.staging.sereno.finance", "otel.staging.sereno.finance"]
  service_env = {
    TEMPORAL_API_KEY_SECRET_ID   = "sereno/staging/temporal/api-key"
    TEMPORAL_CODEC_KEY_SECRET_ID = "sereno/staging/temporal/codec-key"
  }
}

run "launch_shape" {
  command = plan

  assert {
    condition     = aws_instance.host.instance_type == "t4g.small" && aws_instance.host.credit_specification[0].cpu_credits == "unlimited"
    error_message = "The host is a t4g.small that may burst past its CPU baseline."
  }

  assert {
    condition     = aws_instance.host.ami == "ami-0123456789abcdef0" && aws_instance.host.subnet_id == var.subnet_id && aws_instance.host.vpc_security_group_ids == toset([var.security_group_id])
    error_message = "The host runs the AL2023 arm64 AMI from SSM in the public subnet with its security group."
  }

  assert {
    condition     = !strcontains(local.user_data, "enclave")
    error_message = "cloud-init must leave the whole host to the services: nothing is reserved for an enclave."
  }

  assert {
    condition     = strcontains(local.user_data, "bootcmd:") && strcontains(local.user_data, "meta-data/public-ipv4)\" = \"203.0.113.10\"")
    error_message = "Before installing anything, cloud-init waits for the Elastic IP so no download runs over the address it replaces."
  }

  assert {
    condition     = aws_instance.host.user_data_replace_on_change && aws_instance.host.user_data_base64 == base64gzip(local.user_data)
    error_message = "A user_data change replaces the host (immutable server), and the host receives the cloud-init document compressed."
  }

  assert {
    condition     = length(aws_instance.host.user_data_base64) / 4 * 3 < 16384
    error_message = "user_data fits the 16 KB EC2 limit."
  }
}

run "imdsv2_and_no_ssh" {
  command = plan

  assert {
    condition     = aws_instance.host.metadata_options[0].http_tokens == "required" && aws_instance.host.metadata_options[0].http_put_response_hop_limit == 1
    error_message = "The host requires IMDSv2 with a hop limit of 1."
  }

  assert {
    condition     = aws_instance.host.key_name == null
    error_message = "The host has no SSH key; administration goes through Session Manager."
  }

  assert {
    condition     = aws_iam_role_policy_attachment.ssm.policy_arn == "arn:aws:iam::aws:policy/AmazonSSMManagedInstanceCore"
    error_message = "The host role carries AmazonSSMManagedInstanceCore for Session Manager."
  }
}

run "fixed_public_ip" {
  command = plan

  assert {
    condition     = aws_eip_association.host.instance_id == aws_instance.host.id && aws_eip_association.host.allocation_id == aws_eip.host.allocation_id
    error_message = "The Elastic IP is associated with the host."
  }

  assert {
    condition     = output.public_ip == "203.0.113.10" && aws_eip.host.domain == "vpc"
    error_message = "public_ip is the Elastic IP, the fixed address the DNS records point at."
  }
}

run "encrypted_root_volume" {
  command = plan

  assert {
    condition = (
      aws_instance.host.root_block_device[0].encrypted
      && aws_instance.host.root_block_device[0].volume_type == "gp3"
      && aws_instance.host.root_block_device[0].volume_size == 20
    )
    error_message = "The root volume is a 20 GiB encrypted gp3."
  }
}

run "role_least_privilege" {
  command = plan

  assert {
    condition = toset(flatten([
      for s in jsondecode(aws_iam_role_policy.host.policy).Statement : s.Resource if s.Effect == "Allow" && contains(flatten([s.Action]), "rds-db:connect")
      ])) == toset([
      "arn:aws:rds-db:us-east-1:111111111111:dbuser:db-ABCDEFGHIJKLMNOPQRSTUVWXYZ/app_api",
      "arn:aws:rds-db:us-east-1:111111111111:dbuser:db-ABCDEFGHIJKLMNOPQRSTUVWXYZ/app_worker",
      "arn:aws:rds-db:us-east-1:111111111111:dbuser:db-ABCDEFGHIJKLMNOPQRSTUVWXYZ/migrator",
      "arn:aws:rds-db:us-east-1:111111111111:dbuser:*/restore_validator",
    ])
    error_message = "rds-db:connect is limited to app_api, app_worker and migrator on the stack's database, and to restore_validator on any (restored copies have unknown resource ids)."
  }

  assert {
    condition = one(flatten([
      for s in jsondecode(aws_iam_role_policy.host.policy).Statement : s.Resource if s.Effect == "Deny" && contains(flatten([s.Action]), "rds-db:connect")
    ])) == "arn:aws:rds-db:us-east-1:111111111111:dbuser:db-ABCDEFGHIJKLMNOPQRSTUVWXYZ/restore_validator"
    error_message = "restore_validator reads everybody's ledger, so it signs in to restored copies and never to the stack's database."
  }

  assert {
    condition = (
      toset(flatten([
        for s in jsondecode(aws_iam_role_policy.host.policy).Statement : s.Resource if contains(flatten([s.Action]), "rds:DescribeDBInstances")
      ])) == toset(["arn:aws:rds:us-east-1:111111111111:db:awsbackup-restore-test-*"])
      && one([
        for s in jsondecode(aws_iam_role_policy.host.policy).Statement : s if contains(flatten([s.Action]), "backup:PutRestoreValidationResult")
      ]).Action == ["backup:DescribeRestoreJob", "backup:PutRestoreValidationResult"]
    )
    error_message = "The host describes only restore-test instances, and reads and reports restore jobs, nothing else of AWS Backup."
  }

  assert {
    condition     = !strcontains(aws_iam_role_policy.host.policy, var.kms_key_arns["db"])
    error_message = "No statement may name the db key: only RDS uses it."
  }

  assert {
    condition = toset(flatten([
      for s in jsondecode(aws_iam_role_policy.host.policy).Statement : s.Resource if contains(flatten([s.Action]), "kms:Decrypt")
    ])) == toset([var.kms_key_arns["objects"], var.kms_key_arns["keystore"]])
    error_message = "The host decrypts only with the objects and keystore keys."
  }

  assert {
    condition = flatten([
      for s in jsondecode(aws_iam_role_policy.host.policy).Statement : s.Resource if contains(flatten([s.Action]), "kms:GenerateDataKey")
    ]) == [var.kms_key_arns["objects"]]
    error_message = "The host makes data keys only for documents; the key store's key only opens branch keys."
  }

  assert {
    condition = toset(flatten([
      for s in jsondecode(aws_iam_role_policy.host.policy).Statement : s.Resource if contains(flatten([s.Action]), "secretsmanager:GetSecretValue")
    ])) == toset(values(var.secret_arns))
    error_message = "secretsmanager:GetSecretValue is limited to the host's secret set."
  }

  assert {
    condition = alltrue([
      for s in jsondecode(aws_iam_role_policy.host.policy).Statement :
      s.Effect == "Deny" || alltrue([for a in flatten([s.Action]) : !endswith(a, "*")]) && (
        alltrue([for r in flatten([s.Resource]) : r != "*"])
        || flatten([s.Action]) == ["backup:DescribeRestoreJob", "backup:PutRestoreValidationResult"]
      )
    ])
    error_message = "Every statement that allows something names its actions and resources; no wildcards, except the restore-job actions that support no resource-level permissions."
  }
}

run "auto_recovery_on" {
  command = plan

  assert {
    condition     = aws_instance.host.maintenance_options[0].auto_recovery == "default"
    error_message = "EC2 recovers the host automatically after a hardware failure."
  }
}

run "contract_files_and_pinned_caddy" {
  command = plan

  assert {
    condition = alltrue([for line in [
      "DATABASE_HOST=sereno-staging.abcdefghijkl.us-east-1.rds.amazonaws.com",
      "DATABASE_PORT=5432",
      "DATABASE_NAME=sereno",
      "TEMPORAL_CODEC_KEY_SECRET_ID=sereno/staging/temporal/codec-key",
      "API_DOMAIN=api.staging.sereno.finance",
      "AUTH_DOMAIN=auth.staging.sereno.finance",
      "MCP_DOMAIN=mcp.staging.sereno.finance",
      "OTEL_DOMAIN=otel.staging.sereno.finance",
      "ACME_EMAIL=accounts@sereno.finance",
      "ARTIFACTS_BUCKET=sereno-artifacts-111111111111",
    ] : strcontains(local.user_data, line)])
    error_message = "cloud-init writes the service contract, Caddy's domains and the artifacts bucket."
  }

  assert {
    condition = (
      strcontains(local.user_data, "https://github.com/caddyserver/caddy/releases/download/v2.11.7/caddy_2.11.7_linux_arm64.tar.gz")
      && strcontains(local.user_data, "d8fc6d179a5d283028a472a5618564f6ad8a86fed513e64f032b3b0b7cc45e42")
      && strcontains(jsondecode(local.host_bundle)["/etc/caddy/Caddyfile"].content, "disable_http_challenge")
      && strcontains(local.user_data, "install -o root -g root -m 0755 /tmp/caddy/caddy /usr/bin/caddy")
    )
    error_message = "Caddy comes from the pinned GitHub release, checked by SHA-256, with the Caddyfile that disables HTTP-01."
  }

  assert {
    condition     = strcontains(local.user_data, "systemctl enable --now caddy.service sereno-api@8081.service")
    error_message = "Caddy and the API on 8081 are enabled at boot."
  }
}

run "staging_restores_caddy_certificates" {
  command = plan

  assert {
    condition = toset(flatten([
      for s in jsondecode(aws_iam_role_policy.host.policy).Statement : s.Resource if contains(flatten([s.Action]), "s3:PutObject") && !contains(flatten([s.Action]), "s3:DeleteObject")
    ])) == toset(["arn:aws:s3:::sereno-artifacts-111111111111/caddy/*"])
    error_message = "In staging the host reads and writes Caddy's certificates under artifacts/caddy/."
  }

  assert {
    condition     = strcontains(local.user_data, "aws s3 sync s3://sereno-artifacts-111111111111/caddy/")
    error_message = "In staging cloud-init restores Caddy's certificates before Caddy starts."
  }

  assert {
    condition = (
      jsondecode(local.host_bundle)["/usr/local/bin/sereno-tls-backup"].mode == "0755"
      && strcontains(jsondecode(local.host_bundle)["/usr/local/bin/sereno-tls-backup"].content, "aws s3 sync \"$data/\" \"s3://$ARTIFACTS_BUCKET/caddy/\"")
    )
    error_message = "In staging the host carries sereno-tls-backup, which copies Caddy's certificates back to artifacts/caddy/."
  }
}

run "prod_keeps_certificates_on_the_host" {
  command = plan

  variables {
    env   = "prod"
    stack = "prod"
  }

  assert {
    condition     = !strcontains(aws_iam_role_policy.host.policy, "/caddy/") && !strcontains(local.user_data, "s3://${var.artifacts_bucket_name}/caddy/")
    error_message = "Prod neither restores nor backs up certificates in the artifacts bucket."
  }

  assert {
    condition     = !strcontains(local.user_data, "sereno-tls-backup") && !contains(keys(jsondecode(local.host_bundle)), "/usr/local/bin/sereno-tls-backup")
    error_message = "Prod has no certificate backup script."
  }

  assert {
    condition = toset(flatten([
      for s in jsondecode(aws_iam_role_policy.host.policy).Statement : s.Resource if contains(flatten([s.Action]), "s3:GetObject")
      ])) == toset([
      "arn:aws:s3:::sereno-staging-documents-111111111111/documents/*",
      "arn:aws:s3:::sereno-artifacts-111111111111/releases/*",
      "arn:aws:s3:::sereno-artifacts-111111111111/config/otelcol/*",
      "arn:aws:s3:::sereno-artifacts-111111111111/config/host/*",
    ])
    error_message = "The host reads documents, releases, the Collector's configuration and its own bundle only."
  }
}

run "expiry_backstop_off_by_default" {
  command = plan

  assert {
    condition     = aws_instance.host.metadata_options[0].instance_metadata_tags == "disabled"
    error_message = "Without the backstop the host does not expose its tags in instance metadata."
  }

  assert {
    condition     = !strcontains(local.user_data, "sereno-expiry")
    error_message = "Without the backstop the host has no expiry timer."
  }
}

run "staging_stops_at_expiry" {
  command = plan

  variables {
    stop_at_expiry = true
  }

  assert {
    condition     = aws_instance.host.metadata_options[0].instance_metadata_tags == "enabled"
    error_message = "The expiry timer reads the sereno:expires-at tag from instance metadata."
  }

  assert {
    condition     = aws_instance.host.instance_initiated_shutdown_behavior == "stop"
    error_message = "Powering off from the host stops the instance; the next down destroys it."
  }

  assert {
    condition = alltrue([for line in [
      "path: /usr/local/bin/sereno-expiry",
      "meta-data/tags/instance/sereno:expires-at",
      "path: /etc/systemd/system/sereno-expiry.service",
      "path: /etc/systemd/system/sereno-expiry.timer",
      "OnUnitActiveSec=5min",
      "systemctl enable --now sereno-expiry.timer",
    ] : strcontains(local.user_data, line)])
    error_message = "cloud-init installs the expiry script and starts its five-minute timer."
  }

  assert {
    condition     = length(aws_instance.host.user_data_base64) / 4 * 3 < 16384
    error_message = "user_data with the backstop still fits the 16 KB EC2 limit."
  }
}

run "prod_never_stops_itself" {
  command = plan

  variables {
    env            = "prod"
    stack          = "prod"
    stop_at_expiry = true
  }

  expect_failures = [var.stop_at_expiry]
}

run "rejects_temporal_rotator_secret" {
  command = plan

  variables {
    secret_arns = {
      "temporal/api-key"         = "arn:aws:secretsmanager:us-east-1:111111111111:secret:sereno/staging/temporal/api-key-AbCdEf"
      "temporal/rotator-api-key" = "arn:aws:secretsmanager:us-east-1:111111111111:secret:sereno/staging/temporal/rotator-api-key-AbCdEf"
    }
  }

  expect_failures = [var.secret_arns]
}

run "rejects_temporal_admin_secret" {
  command = plan

  variables {
    secret_arns = {
      "temporal/api-key"       = "arn:aws:secretsmanager:us-east-1:111111111111:secret:sereno/staging/temporal/api-key-AbCdEf"
      "temporal/admin-api-key" = "arn:aws:secretsmanager:us-east-1:111111111111:secret:sereno/staging/temporal/admin-api-key-AbCdEf"
    }
  }

  expect_failures = [var.secret_arns]
}

run "rejects_secret_arn_as_id" {
  command = plan

  variables {
    service_env = {
      TEMPORAL_CODEC_KEY_SECRET_ID = "arn:aws:secretsmanager:us-east-1:111111111111:secret:sereno/staging/temporal/codec-key-AbCdEf"
    }
  }

  expect_failures = [var.service_env]
}

# EnvironmentFile overrides a unit's Environment, so the contract must not redefine what the units set.
run "rejects_unit_owned_env" {
  command = plan

  variables {
    service_env = {
      DATABASE_USER = "postgres"
    }
  }

  expect_failures = [var.service_env]
}

run "collector_installed_and_sampling_by_env" {
  command = plan

  variables {
    env   = "prod"
    stack = "prod"
  }

  assert {
    condition = (
      strcontains(local.user_data, "https://github.com/open-telemetry/opentelemetry-collector-releases/releases/download/v0.164.0/otelcol-contrib_0.164.0_linux_arm64.tar.gz")
      && strcontains(local.user_data, "8bd4a7f443405522a2175cc1a8675f9e99cc047c7181b73461efd08efbba38d3")
      && strcontains(local.user_data, "install -o root -g root -m 0755 /tmp/otelcol/otelcol-contrib /usr/bin/otelcol-contrib")
    )
    error_message = "otelcol-contrib comes from the pinned release, checked by SHA-256."
  }

  assert {
    condition     = strcontains(local.user_data, "SAMPLING_PERCENTAGE=10\n") && strcontains(local.user_data, "SERENO_ENV=prod\n")
    error_message = "Prod keeps 10 % of the ordinary traces."
  }
}

run "staging_keeps_every_trace" {
  command = plan

  assert {
    condition     = strcontains(local.user_data, "SAMPLING_PERCENTAGE=100\n") && strcontains(local.user_data, "SERENO_ENV=staging\n")
    error_message = "Staging keeps every trace."
  }
}

run "collector_config_is_a_checked_artifact" {
  command = plan

  assert {
    condition = (
      aws_s3_object.collector_config.bucket == "sereno-artifacts-111111111111"
      && aws_s3_object.collector_config.key == "config/otelcol/${sha256(file("../../collector/collector.yaml"))}.yaml"
      && aws_s3_object.collector_config.source_hash == filemd5("../../collector/collector.yaml")
    )
    error_message = "The apply uploads collector.yaml under config/otelcol/, named by its SHA-256."
  }

  assert {
    condition = (
      strcontains(local.user_data, "aws s3 cp s3://sereno-artifacts-111111111111/config/otelcol/${sha256(file("../../collector/collector.yaml"))}.yaml /tmp/otelcol.yaml")
      && strcontains(local.user_data, "echo \"${sha256(file("../../collector/collector.yaml"))}  /tmp/otelcol.yaml\" | sha256sum --check --quiet -")
      && strcontains(local.user_data, "install -D -o root -g root -m 0644 /tmp/otelcol.yaml /etc/otelcol/config.yaml")
    )
    error_message = "cloud-init fetches the configuration and installs it only if its SHA-256 matches, so a new configuration is a new host."
  }
}

run "collector_secrets_by_reference_only" {
  command = plan

  assert {
    condition     = !strcontains(local.user_data, "GRAFANA_API_TOKEN=") && !strcontains(local.user_data, "OTLP_BEARER_TOKEN=")
    error_message = "user_data carries no Collector credential."
  }

  assert {
    condition = contains(flatten([
      for s in jsondecode(aws_iam_role_policy.host.policy).Statement : s.Resource if contains(flatten([s.Action]), "secretsmanager:GetSecretValue")
    ]), var.secret_arns["telemetry/keys"])
    error_message = "The host may read telemetry/keys."
  }

  assert {
    condition = alltrue([for line in [
      "GRAFANA_TOKENS_SECRET_ID=${var.secret_arns["grafana/tokens"]}\n",
      "TELEMETRY_KEYS_SECRET_ID=${var.secret_arns["telemetry/keys"]}\n",
      "GRAFANA_OTLP_ENDPOINT=https://otlp-gateway-prod-us-east-6.grafana.net/otlp\n",
      "GRAFANA_INSTANCE_ID=1928803\n",
      "AWS_REGION=us-east-1\n",
    ] : strcontains(local.user_data, line)])
    error_message = "The Collector's environment names its two secrets and carries Grafana's endpoint and instance id."
  }

  assert {
    condition     = alltrue([for v in values(local.collector_env) : !strcontains(v, "user-hash-key")]) && strcontains(local.user_data, "path: /etc/otelcol/env")
    error_message = "The Collector's environment never names the user hash key."
  }

  assert {
    condition = (
      jsondecode(local.host_bundle)["/etc/systemd/system/otelcol.service"].mode == "0644"
      && jsondecode(local.host_bundle)["/etc/systemd/system/otelcol-secrets.service"].mode == "0644"
      && jsondecode(local.host_bundle)["/usr/local/bin/otelcol-secrets"].mode == "0755"
    )
    error_message = "The host bundle carries the Collector's two units and its credentials script."
  }

  assert {
    condition = alltrue([for line in [
      "DynamicUser=yes",
      "MemoryMax=320M",
      "Environment=GOMEMLIMIT=256MiB",
      "EnvironmentFile=/run/otelcol/env",
      "Requires=otelcol-secrets.service",
      "Restart=on-failure",
    ] : strcontains(jsondecode(local.host_bundle)["/etc/systemd/system/otelcol.service"].content, line)])
    error_message = "The Collector runs as a dynamic user under its memory limits, with the credentials otelcol-secrets.service writes to tmpfs."
  }

  assert {
    condition = alltrue([for line in [
      "ExecStart=/usr/local/bin/otelcol-secrets",
      "Type=oneshot",
      "RemainAfterExit=yes",
      "RuntimeDirectory=otelcol",
      "RuntimeDirectoryMode=0700",
      "Before=otelcol.service",
      "Restart=on-failure",
      "RestartSec=5min\n",
      "StartLimitIntervalSec=1h\n",
      "StartLimitBurst=6\n",
    ] : strcontains(jsondecode(local.host_bundle)["/etc/systemd/system/otelcol-secrets.service"].content, line)])
    error_message = "A separate one-shot unit reads the Collector's credentials into /run/otelcol before the Collector starts."
  }
}

run "collector_needs_its_secrets" {
  command = plan

  variables {
    secret_arns = {
      "temporal/api-key" = "arn:aws:secretsmanager:us-east-1:111111111111:secret:sereno/staging/temporal/api-key-AbCdEf"
      "grafana/tokens"   = "arn:aws:secretsmanager:us-east-1:111111111111:secret:sereno/staging/grafana/tokens-AbCdEf"
    }
  }

  expect_failures = [var.secret_arns]
}

run "sampling_override_is_a_percentage" {
  command = plan

  variables {
    sampling_percentage = 101
  }

  expect_failures = [var.sampling_percentage]
}

# The Collector faces the internet; instance metadata would hand it the host role (every secret, key and document).
run "collector_cannot_reach_instance_metadata" {
  command = plan

  assert {
    condition     = strcontains(jsondecode(local.host_bundle)["/etc/systemd/system/otelcol.service"].content, "IPAddressDeny=169.254.169.254/32 fd00:ec2::254/128\n")
    error_message = "otelcol.service cannot reach instance metadata over IPv4 or IPv6."
  }

  assert {
    condition     = !strcontains(jsondecode(local.host_bundle)["/etc/systemd/system/otelcol-secrets.service"].content, "IPAddressDeny")
    error_message = "otelcol-secrets.service, which reads the credentials with the host role, is the one that reaches instance metadata."
  }
}

# Staging's secrets hold no value at boot, so a failing Collector start must not stop runcmd before the
# expiry backstop is armed.
run "boot_never_waits_for_the_collector" {
  command = plan

  variables {
    stop_at_expiry = true
  }

  assert {
    condition     = can(regex("(?s)systemctl enable --now sereno-expiry.timer\n.*systemctl enable otelcol.service && systemctl start --no-block otelcol.service\n", local.user_data))
    error_message = "The expiry timer is armed before the Collector, which is only queued (start --no-block)."
  }

  assert {
    condition     = !can(regex("enable --now[^\n]*otelcol", local.user_data))
    error_message = "No blocking start waits for the Collector."
  }
}

run "user_data_hash_is_visible" {
  command = plan

  assert {
    condition     = aws_instance.host.tags["user-data-sha256"] == sha256(local.user_data)
    error_message = "The host carries the SHA-256 of its uncompressed cloud-init, so a plan shows when it changes."
  }
}

run "deploy_tooling" {
  command = plan

  assert {
    condition = (
      alltrue([for name, file in {
        "sereno-deploy"            = "../../host/sereno-deploy.sh"
        "sereno-canary"            = "../../host/canary.sh"
        "sereno-worker-rollout"    = "../../../scripts/deploy/temporal-rollout.sh"
        "sereno-verify-artifact"   = "../../../scripts/deploy/verify-artifact.sh"
        "sereno-restore-validator" = "../../host/sereno-restore-validator.sh"
      } : jsondecode(local.host_bundle)["/usr/local/bin/${name}"] == { mode = "0755", content = file(file) }])
      && alltrue([for filter in ["canary-verdict", "idle-port", "api-weights", "grafana-alerts-ok", "slot-free", "version-healthy"] :
      jsondecode(local.host_bundle)["/usr/local/share/sereno/jq/${filter}.jq"].mode == "0644"])
    )
    error_message = "The host bundle carries sereno-deploy, the API canary, the worker rollout, the release verifier, the restore validator's runner and their jq filters."
  }

  assert {
    condition     = strcontains(local.user_data, "packages:\n  # Unpacks the host bundle; the deploy filters (sereno-canary, sereno-worker-rollout).\n  - jq\n")
    error_message = "The host installs jq from the AL2023 repository for the bundle and the deploy filters."
  }

  assert {
    condition     = strcontains(local.user_data, "  - path: /etc/caddy/weights.env\n    permissions: \"0644\"\n    content: |\n      W8081=100\n      W8082=0\n")
    error_message = "The first boot writes weights.env with all traffic on 8081."
  }

  assert {
    condition     = strcontains(jsondecode(local.host_bundle)["/etc/systemd/system/caddy.service"].content, "EnvironmentFile=/etc/caddy/weights.env\n")
    error_message = "Caddy loads the API's weights from weights.env at every start and reload."
  }

  assert {
    condition = regex("(?s)path: /etc/sereno/deploy.env\n(.*?)\n  - path:", local.user_data)[0] == join("\n", [
      "    permissions: \"0600\"",
      "    content: |",
      "      ARTIFACTS_BUCKET=sereno-artifacts-111111111111",
      "      GRAFANA_TOKENS_SECRET_ID=${var.secret_arns["grafana/tokens"]}",
      "      GRAFANA_URL=https://shorthaddock1971.grafana.net",
      "      SERENO_ENV=staging",
    ])
    error_message = "deploy.env names the artifacts bucket, the environment whose release key verifies, and the Grafana stack and token secret the canary reads; never a token."
  }
}

run "host_bundle_is_a_checked_artifact" {
  command = plan

  assert {
    condition = (
      aws_s3_object.host_bundle.bucket == "sereno-artifacts-111111111111"
      && aws_s3_object.host_bundle.key == "config/host/${sha256(local.host_bundle)}.json"
      && aws_s3_object.host_bundle.content == local.host_bundle
    )
    error_message = "The apply uploads the host bundle under config/host/, named by its SHA-256."
  }

  assert {
    condition = (
      strcontains(local.user_data, "aws s3 cp s3://sereno-artifacts-111111111111/config/host/${sha256(local.host_bundle)}.json /tmp/host.json")
      && strcontains(local.user_data, "echo \"${sha256(local.host_bundle)}  /tmp/host.json\" | sha256sum --check --quiet -")
    )
    error_message = "cloud-init fetches the bundle and writes its files only if its SHA-256 matches, so a new bundle is a new host."
  }

  assert {
    condition     = strcontains(local.user_data, sha256(local.host_bundle))
    error_message = "A change to any host file changes user_data, and so the host."
  }

  assert {
    condition = alltrue([for file_path, file in jsondecode(local.host_bundle) :
      startswith(file_path, "/etc/") || startswith(file_path, "/usr/local/")
    ]) && !strcontains(local.user_data, "path: /usr/local/bin/sereno-deploy")
    error_message = "The bundle writes only under /etc and /usr/local; user_data carries none of its files."
  }

  # Room for the worker's units and what comes after; the limit is 16 KB.
  assert {
    condition     = length(aws_instance.host.user_data_base64) / 4 * 3 < 8192
    error_message = "user_data keeps to the bootstrap: under half of EC2's limit."
  }
}

run "worker_versioning_tooling" {
  command = plan

  assert {
    condition = (
      strcontains(local.user_data, "https://github.com/temporalio/cli/releases/download/v1.10.0/temporal_cli_1.10.0_linux_arm64.tar.gz")
      && strcontains(local.user_data, "echo \"6e526d2f089bf5acead2129f1f63e303b848410d5d9d86b9255359dcea6eaaa8  /tmp/temporal.tar.gz\" | sha256sum --check --quiet -")
      && strcontains(local.user_data, "install -o root -g root -m 0755 /tmp/temporal/temporal /usr/local/bin/temporal")
    )
    error_message = "The Temporal CLI the rollout runs comes from the pinned release, checked by SHA-256."
  }

  # The drill in infra.yml proves the rollout with the same release the host runs.
  assert {
    condition = (
      strcontains(file("../../../.github/workflows/infra.yml"), "https://github.com/temporalio/cli/releases/download/v${var.temporal_cli_version}/temporal_cli_${var.temporal_cli_version}_linux_arm64.tar.gz")
      && strcontains(file("../../../.github/workflows/infra.yml"), "echo \"${var.temporal_cli_sha256}  $RUNNER_TEMP/temporal.tar.gz\" | sha256sum -c -")
    )
    error_message = "infra.yml's Temporal CLI is the host's: the same version and SHA-256 as temporal_cli_version and temporal_cli_sha256."
  }

  assert {
    condition = alltrue([for line in [
      "Environment=DATABASE_USER=app_worker TEMPORAL_DEPLOYMENT_NAME=sereno-worker\n",
      "EnvironmentFile=/etc/sereno/env\nEnvironmentFile=/opt/sereno/worker/%i/build.env\n",
      "ExecStart=/opt/sereno/worker/%i/worker\n",
    ] : strcontains(jsondecode(local.host_bundle)["/etc/systemd/system/sereno-worker@.service"].content, line)])
    error_message = "Each worker slot polls as a version of sereno-worker whose Build ID sereno-deploy wrote beside its binary."
  }
}

run "rejects_worker_versioning_env" {
  command = plan

  variables {
    service_env = {
      TEMPORAL_BUILD_ID = "main"
    }
  }

  expect_failures = [var.service_env]
}

run "grafana_url_is_a_stack_url" {
  command = plan

  variables {
    grafana_url = "http://shorthaddock1971.grafana.net/"
  }

  expect_failures = [var.grafana_url]
}

run "artifacts_reached_in_their_own_region" {
  command = plan

  assert {
    condition     = aws_s3_object.host_bundle.region == "us-east-1" && aws_s3_object.collector_config.region == "us-east-1"
    error_message = "Without an artifacts region the host's files go to the bucket in the provider's region."
  }
}

run "artifacts_in_another_region" {
  command = plan

  override_data {
    target          = data.aws_region.current
    override_during = plan
    values = {
      region = "us-east-2"
    }
  }

  variables {
    az               = "us-east-2a"
    artifacts_region = "us-east-1"
  }

  assert {
    condition     = aws_s3_object.host_bundle.region == "us-east-1" && aws_s3_object.collector_config.region == "us-east-1"
    error_message = "A host in another region still uploads its files to the artifacts bucket where that bucket lives."
  }

  assert {
    condition     = aws_instance.host.availability_zone == "us-east-2a"
    error_message = "The host must sit in the zone given for its region."
  }
}

run "rejects_a_zone_of_another_region" {
  command = plan

  override_data {
    target          = data.aws_region.current
    override_during = plan
    values = {
      region = "us-east-2"
    }
  }

  expect_failures = [aws_instance.host]
}
