data "aws_caller_identity" "current" {}

data "aws_region" "current" {}

# Latest AL2023 arm64 AMI; the instance ignores later releases, so a new AMI never replaces a running host.
data "aws_ssm_parameter" "al2023_arm64" {
  name = "/aws/service/ami-amazon-linux-latest/al2023-ami-kernel-default-arm64"
}

locals {
  name    = "sereno-${var.stack}-host"
  staging = var.env == "staging"

  # The artifacts bucket a host reads may live outside the provider's region.
  artifacts_region = coalesce(var.artifacts_region, data.aws_region.current.region)

  domains = {
    for service in ["api", "auth", "mcp", "otel"] :
    "${upper(service)}_DOMAIN" => one([for h in var.hostnames : h if startswith(h, "${service}.")])
  }

  # Set by the module and the units; systemd's EnvironmentFile would override the units' Environment.
  reserved_env = ["PORT", "DATABASE_USER", "DATABASE_HOST", "DATABASE_PORT", "DATABASE_NAME", "TEMPORAL_DEPLOYMENT_NAME", "TEMPORAL_BUILD_ID"]
  service_env = merge(var.service_env, {
    DATABASE_HOST = var.db_endpoint
    DATABASE_PORT = tostring(var.db_port)
    DATABASE_NAME = var.db_name
  })
  caddy_env = merge(local.domains, { ACME_EMAIL = var.acme_email })

  # Read by sereno-deploy and sereno-canary: where releases come from, whose key signs them and the Grafana
  # rules a canary watches, with the secret that holds the read token (alerting_read_token).
  deploy_env = {
    ARTIFACTS_BUCKET         = var.artifacts_bucket_name
    SERENO_ENV               = var.env
    GRAFANA_URL              = var.grafana_url
    GRAFANA_TOKENS_SECRET_ID = var.secret_arns["grafana/tokens"]
  }

  # Not secrets: the Collector's credentials are read at start by otelcol-secrets.
  collector_config = "${path.module}/../../collector/collector.yaml"
  collector_env = {
    SERENO_ENV               = var.env
    SAMPLING_PERCENTAGE      = tostring(coalesce(var.sampling_percentage, var.env == "prod" ? 10 : 100))
    SLOW_TRACE_MS            = "2000"
    GRAFANA_OTLP_ENDPOINT    = var.grafana_otlp_endpoint
    GRAFANA_INSTANCE_ID      = var.grafana_instance_id
    GRAFANA_TOKENS_SECRET_ID = var.secret_arns["grafana/tokens"]
    TELEMETRY_KEYS_SECRET_ID = var.secret_arns["telemetry/keys"]
    AWS_REGION               = data.aws_region.current.region
  }

  # https://docs.aws.amazon.com/AmazonRDS/latest/UserGuide/UsingWithRDS.IAMDBAuth.IAMPolicy.html
  db_users = ["app_api", "app_worker", "migrator"]
  db_user_arns = [
    for user in local.db_users :
    "arn:aws:rds-db:${data.aws_region.current.region}:${data.aws_caller_identity.current.account_id}:dbuser:${var.db_resource_id}/${user}"
  ]
  # Restore tests create instances named awsbackup-restore-test-<random>, whose resource ids nobody knows in advance:
  # https://docs.aws.amazon.com/aws-backup/latest/devguide/restore-testing-inferred-metadata.html
  restore_test_db_arn           = "arn:aws:rds:${data.aws_region.current.region}:${data.aws_caller_identity.current.account_id}:db:awsbackup-restore-test-*"
  restore_validator_db_user_arn = "arn:aws:rds-db:${data.aws_region.current.region}:${data.aws_caller_identity.current.account_id}:dbuser:*/restore_validator"

  caddy_backup_statements = [
    {
      Sid       = "ListCaddyCertificates"
      Effect    = "Allow"
      Action    = ["s3:ListBucket"]
      Resource  = [var.artifacts_bucket_arn]
      Condition = { StringLike = { "s3:prefix" = ["caddy/*"] } }
    },
    {
      Sid      = "BackUpCaddyCertificates"
      Effect   = "Allow"
      Action   = ["s3:GetObject", "s3:PutObject"]
      Resource = ["${var.artifacts_bucket_arn}/caddy/*"]
    },
  ]

  host_files   = "${path.module}/../../host"
  deploy_files = "${path.module}/../../../scripts/deploy"

  # The host's units, configuration and tooling exceed what user_data can carry, so they travel as one
  # artifact named by its SHA-256 (path => mode and content), which cloud-init checks before it writes them.
  host_bundle = jsonencode(merge(
    { for file_path, content in {
      "/etc/caddy/Caddyfile"                            = file("${local.host_files}/Caddyfile")
      "/etc/systemd/system/caddy.service"               = file("${local.host_files}/caddy.service")
      "/etc/systemd/system/sereno-api@.service"         = file("${local.host_files}/sereno-api@.service")
      "/etc/systemd/system/sereno-worker@.service"      = file("${local.host_files}/sereno-worker@.service")
      "/etc/systemd/system/otelcol.service"             = file("${local.host_files}/otelcol.service")
      "/etc/systemd/system/otelcol-secrets.service"     = file("${local.host_files}/otelcol-secrets.service")
      "/usr/local/share/sereno/jq/canary-verdict.jq"    = file("${local.host_files}/jq/canary-verdict.jq")
      "/usr/local/share/sereno/jq/idle-port.jq"         = file("${local.host_files}/jq/idle-port.jq")
      "/usr/local/share/sereno/jq/api-weights.jq"       = file("${local.host_files}/jq/api-weights.jq")
      "/usr/local/share/sereno/jq/grafana-alerts-ok.jq" = file("${local.deploy_files}/jq/grafana-alerts-ok.jq")
      "/usr/local/share/sereno/jq/slot-free.jq"         = file("${local.deploy_files}/jq/slot-free.jq")
      "/usr/local/share/sereno/jq/version-healthy.jq"   = file("${local.deploy_files}/jq/version-healthy.jq")
    } : file_path => { mode = "0644", content = content } },
    { for file_path, content in merge(
      {
        "/usr/local/bin/sereno-deploy"            = file("${local.host_files}/sereno-deploy.sh")
        "/usr/local/bin/sereno-canary"            = file("${local.host_files}/canary.sh")
        "/usr/local/bin/sereno-worker-rollout"    = file("${local.deploy_files}/temporal-rollout.sh")
        "/usr/local/bin/sereno-verify-artifact"   = file("${local.deploy_files}/verify-artifact.sh")
        "/usr/local/bin/sereno-restore-validator" = file("${local.host_files}/sereno-restore-validator.sh")
        "/usr/local/bin/otelcol-secrets"          = file("${local.host_files}/otelcol-secrets.sh")
      },
      local.staging ? { "/usr/local/bin/sereno-tls-backup" = file("${local.host_files}/sereno-tls-backup.sh") } : {},
    ) : file_path => { mode = "0755", content = content } },
  ))

  user_data = templatefile("${path.module}/cloud-init.yaml.tftpl", {
    caddy_version        = var.caddy_version
    caddy_sha256         = var.caddy_sha256
    otelcol_version      = var.otelcol_version
    otelcol_sha256       = var.otelcol_sha256
    otelcol_config_key   = aws_s3_object.collector_config.key
    otelcol_config_sha   = filesha256(local.collector_config)
    temporal_cli_version = var.temporal_cli_version
    temporal_cli_sha256  = var.temporal_cli_sha256
    host_bundle_key      = aws_s3_object.host_bundle.key
    host_bundle_sha      = sha256(local.host_bundle)
    collector_env        = local.collector_env
    service_env          = local.service_env
    caddy_env            = local.caddy_env
    deploy_env           = local.deploy_env
    artifacts_bucket     = var.artifacts_bucket_name
    restore_caddy        = local.staging
    stop_at_expiry       = var.stop_at_expiry
    public_ip            = aws_eip.host.public_ip
    # The expiry backstop stays in user_data, so it runs even when the bundle cannot be fetched.
    files = merge(
      # Only at the first boot: afterwards every deploy owns the weights, and a restart keeps them.
      { "/etc/caddy/weights.env" = "W8081=100\nW8082=0\n" },
      var.stop_at_expiry ? {
        "/etc/systemd/system/sereno-expiry.service" = file("${local.host_files}/sereno-expiry.service")
        "/etc/systemd/system/sereno-expiry.timer"   = file("${local.host_files}/sereno-expiry.timer")
      } : {},
    )
    scripts = var.stop_at_expiry ? { "/usr/local/bin/sereno-expiry" = file("${local.host_files}/sereno-expiry.sh") } : {}
  })
}

# The Collector's configuration exceeds what user_data can carry, so the apply ships it as an artifact named
# by its SHA-256, which cloud-init checks: a new configuration is a new host, like any user_data change.
resource "aws_s3_object" "collector_config" {
  #checkov:skip=CKV_AWS_186:The artifacts bucket encrypts with SSE-S3 like the releases beside it; the file holds no secret
  region       = local.artifacts_region
  bucket       = var.artifacts_bucket_name
  key          = "config/otelcol/${filesha256(local.collector_config)}.yaml"
  source       = local.collector_config
  source_hash  = filemd5(local.collector_config)
  content_type = "application/yaml"

  tags = {
    component = "host"
  }
}

resource "aws_s3_object" "host_bundle" {
  #checkov:skip=CKV_AWS_186:The artifacts bucket encrypts with SSE-S3 like the releases beside it; the bundle holds no secret
  region       = local.artifacts_region
  bucket       = var.artifacts_bucket_name
  key          = "config/host/${sha256(local.host_bundle)}.json"
  content      = local.host_bundle
  content_type = "application/json"

  tags = {
    component = "host"
  }
}

resource "aws_iam_role" "host" {
  name = local.name
  assume_role_policy = jsonencode({
    Version = "2012-10-17"
    Statement = [{
      Effect    = "Allow"
      Principal = { Service = "ec2.amazonaws.com" }
      Action    = "sts:AssumeRole"
    }]
  })

  tags = {
    component = "host"
  }
}

resource "aws_iam_role_policy_attachment" "ssm" {
  role       = aws_iam_role.host.name
  policy_arn = "arn:aws:iam::aws:policy/AmazonSSMManagedInstanceCore"
}

resource "aws_iam_role_policy" "host" {
  name = "host"
  role = aws_iam_role.host.id
  policy = jsonencode({
    Version = "2012-10-17"
    Statement = concat(
      [
        {
          Sid      = "ConnectAsServiceUsers"
          Effect   = "Allow"
          Action   = ["rds-db:connect"]
          Resource = local.db_user_arns
        },
        # restore_validator reads only the recovery marker, the migration history and the ledgers.
        {
          Sid      = "ConnectToRestoredCopies"
          Effect   = "Allow"
          Action   = ["rds-db:connect"]
          Resource = [local.restore_validator_db_user_arn]
        },
        # It can list everybody and read their ledgers, so never on the database in use.
        {
          Sid      = "KeepTheValidatorOutOfTheDatabaseInUse"
          Effect   = "Deny"
          Action   = ["rds-db:connect"]
          Resource = [replace(local.restore_validator_db_user_arn, "dbuser:*/", "dbuser:${var.db_resource_id}/")]
        },
        {
          Sid      = "FindRestoredCopies"
          Effect   = "Allow"
          Action   = ["rds:DescribeDBInstances"]
          Resource = [local.restore_test_db_arn]
        },
        # Neither action supports resource-level permissions:
        # https://docs.aws.amazon.com/service-authorization/latest/reference/list_awsbackup.html
        {
          Sid      = "ReportRestoreValidation"
          Effect   = "Allow"
          Action   = ["backup:DescribeRestoreJob", "backup:PutRestoreValidationResult"]
          Resource = ["*"]
        },
        {
          Sid      = "ListDocuments"
          Effect   = "Allow"
          Action   = ["s3:ListBucket"]
          Resource = [var.bucket_arns["documents"]]
        },
        {
          # Not destroyed-keys/, the list of the keys never to be used again: only administrators write there.
          Sid      = "ReadWriteDocuments"
          Effect   = "Allow"
          Action   = ["s3:GetObject", "s3:PutObject", "s3:DeleteObject"]
          Resource = ["${var.bucket_arns["documents"]}/documents/*"]
        },
        {
          Sid      = "ReadReleases"
          Effect   = "Allow"
          Action   = ["s3:GetObject"]
          Resource = ["${var.artifacts_bucket_arn}/releases/*"]
        },
        {
          Sid      = "ReadHostConfig"
          Effect   = "Allow"
          Action   = ["s3:GetObject"]
          Resource = ["${var.artifacts_bucket_arn}/config/otelcol/*", "${var.artifacts_bucket_arn}/config/host/*"]
        },
        {
          Sid      = "UseObjectsKey"
          Effect   = "Allow"
          Action   = ["kms:Decrypt", "kms:GenerateDataKey"]
          Resource = [var.kms_key_arns["objects"]]
        },
        {
          Sid      = "OpenBranchKeys"
          Effect   = "Allow"
          Action   = ["kms:Decrypt"]
          Resource = [var.kms_key_arns["keystore"]]
        },
        # The hierarchical keyring only reads branch keys; creating or versioning them is an administrator
        # operation: https://docs.aws.amazon.com/database-encryption-sdk/latest/devguide/keystore-least-privilege.html
        {
          Sid      = "ReadBranchKeys"
          Effect   = "Allow"
          Action   = ["dynamodb:GetItem"]
          Resource = [var.keystore_table_arn]
        },
        {
          Sid      = "ReadHostSecrets"
          Effect   = "Allow"
          Action   = ["secretsmanager:GetSecretValue"]
          Resource = values(var.secret_arns)
        },
      ],
      # Staging is rebuilt every session; keeping its certificates avoids Let's Encrypt's duplicate-certificate limit.
      [for statement in local.caddy_backup_statements : statement if local.staging],
    )
  })
}

resource "aws_iam_instance_profile" "host" {
  name = local.name
  role = aws_iam_role.host.name

  tags = {
    component = "host"
  }
}

resource "aws_instance" "host" {
  #checkov:skip=CKV_AWS_88:The host is the public endpoint behind its Elastic IP; its security group admits only 443 (ADR 0011)
  #checkov:skip=CKV_AWS_126:Host metrics go to Grafana through the OpenTelemetry Collector (ADR 0009), not CloudWatch
  ami                    = data.aws_ssm_parameter.al2023_arm64.insecure_value
  instance_type          = var.instance_type
  availability_zone      = var.az
  subnet_id              = var.subnet_id
  vpc_security_group_ids = [var.security_group_id]
  iam_instance_profile   = aws_iam_instance_profile.host.name
  ebs_optimized          = true
  # Egress during boot (packages, Caddy) until the Elastic IP replaces this address.
  associate_public_ip_address = true

  # A boot or a deploy may burst past the CPU baseline; the surplus it does not earn back is billed.
  # https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/burstable-performance-instances-unlimited-mode.html
  credit_specification {
    cpu_credits = "unlimited"
  }

  metadata_options {
    http_endpoint               = "enabled"
    http_tokens                 = "required"
    http_put_response_hop_limit = 1
    # https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/work-with-tags-in-IMDS.html
    instance_metadata_tags = var.stop_at_expiry ? "enabled" : "disabled"
  }

  # A power-off from the host (the expiry timer) stops the instance; only Terraform terminates it.
  instance_initiated_shutdown_behavior = "stop"

  maintenance_options {
    auto_recovery = "default"
  }

  root_block_device {
    volume_type = "gp3"
    volume_size = var.root_volume_gb
    encrypted   = true

    tags = {
      component = "host"
    }
  }

  # Compressed so the host files fit EC2's 16 KB user_data limit; cloud-init detects gzip and expands it:
  # https://cloudinit.readthedocs.io/en/latest/explanation/format.html
  user_data_base64            = base64gzip(local.user_data)
  user_data_replace_on_change = true

  tags = {
    Name      = local.name
    component = "host"
    # user_data travels compressed; its hash shows in a plan when the cloud-init document changes.
    user-data-sha256 = sha256(local.user_data)
  }

  lifecycle {
    ignore_changes = [ami]

    # The zone is a variable so the same host runs in the recovery region; it must be that region's.
    precondition {
      condition     = startswith(var.az, data.aws_region.current.region)
      error_message = "az must be a zone of ${data.aws_region.current.region}, the provider's region."
    }
  }

  depends_on = [aws_iam_role_policy_attachment.ssm, aws_iam_role_policy.host]
}

resource "aws_eip" "host" {
  domain = "vpc"

  tags = {
    Name      = local.name
    component = "host"
  }
}

resource "aws_eip_association" "host" {
  instance_id   = aws_instance.host.id
  allocation_id = aws_eip.host.allocation_id
}
