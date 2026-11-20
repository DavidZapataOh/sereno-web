data "aws_caller_identity" "current" {}

data "aws_iam_session_context" "current" {
  arn = data.aws_caller_identity.current.arn
}

data "aws_region" "current" {}

locals {
  account_id = data.aws_caller_identity.current.account_id
  member     = var.env != "management"

  # The OIDC sub claim of a repository with immutable subject claims:
  # GET /repos/DavidZapataOh/sereno-web/actions/oidc/customization/sub -> sub_claim_prefix.
  repository = "DavidZapataOh@37819456/sereno-web@1460251128"

  # Without GitHub environments (not available for private repositories on the Free plan),
  # apply is bound to the infra workflow on main and plan also runs on pull requests. In staging,
  # the staging workflow on main also applies: it brings sessions up and down. In prod, the backup
  # checks try, as the administrator, to delete a recovery point that the vault lock must protect. The staging
  # region drill applies a recovery stack in the recovery region, for hours, so its sessions last 6.
  apply_workflows = concat(
    [".github/workflows/infra.yml@refs/heads/main"],
    var.env == "staging" ? [for w in ["staging", "region-drill"] : ".github/workflows/${w}.yml@refs/heads/main"] : [],
    var.env == "prod" ? [".github/workflows/backup-checks.yml@refs/heads/main"] : [],
  )
  # Releases are built and signed by release.yml, which the prod deploy workflow calls; in staging the
  # drills also deploy.
  deploy_workflows = concat(
    [for w in ["release", "deploy-prod"] : ".github/workflows/${w}.yml@refs/heads/main"],
    var.env == "staging" ? [for w in ["canary-drill", "migration-drill"] : ".github/workflows/${w}.yml@refs/heads/main"] : [],
  )
  # Prod's deploy records the commit of each service's last promoted release here (deploy-prod.yml), and
  # ships the next commits by comparing with it. The deploy role writes it, not the host: the host's role is
  # also what its internet-facing services run with, and a forged value would stop deploys.
  deployed_parameters          = var.env == "prod" ? { for service in ["api", "worker"] : service => "/sereno/prod/deployed/${service}" } : {}
  artifacts_bucket_arn         = "arn:aws:s3:::sereno-artifacts-${local.account_id}"
  release_public_key_parameter = "/sereno/${var.env}/release-signing/public-key"
  region                       = data.aws_region.current.region

  ci_roles = local.member ? {
    github-terraform-plan = {
      subjects          = ["pull_request", "ref:refs/heads/main"]
      workflows         = []
      policy_arns       = ["arn:aws:iam::aws:policy/ReadOnlyAccess"]
      policy            = null
      state_access      = "read"
      max_session_hours = 1
    }
    github-terraform-apply = {
      subjects     = ["ref:refs/heads/main"]
      workflows    = local.apply_workflows
      policy_arns  = ["arn:aws:iam::aws:policy/AdministratorAccess"]
      policy       = null
      state_access = "write"
      # Only staging's: the region drill runs for up to its 4-hour budget plus the backups before it.
      max_session_hours = var.env == "staging" ? 6 : 1
    }
    # Publishes releases and runs sereno-deploy on the host; never touches the state.
    github-deploy = {
      subjects          = ["ref:refs/heads/main"]
      workflows         = local.deploy_workflows
      policy_arns       = []
      state_access      = "none"
      max_session_hours = 1
      policy = jsonencode({
        Version = "2012-10-17"
        Statement = concat([
          {
            Sid      = "PublishReleases"
            Effect   = "Allow"
            Action   = "s3:PutObject"
            Resource = "${local.artifacts_bucket_arn}/releases/*"
          },
          # https://docs.aws.amazon.com/systems-manager/latest/userguide/run-command-setting-up.html
          {
            Sid       = "RunCommandsOnTheHost"
            Effect    = "Allow"
            Action    = "ssm:SendCommand"
            Resource  = "arn:aws:ec2:${local.region}:${local.account_id}:instance/*"
            Condition = { StringEquals = { "ssm:resourceTag/component" = "host" } }
          },
          {
            Sid      = "RunShellScripts"
            Effect   = "Allow"
            Action   = "ssm:SendCommand"
            Resource = "arn:aws:ssm:${local.region}::document/AWS-RunShellScript"
          },
          {
            Sid    = "FindTheHostAndTheReleaseKey"
            Effect = "Allow"
            Action = "ssm:GetParameter"
            Resource = [
              "arn:aws:ssm:${local.region}:${local.account_id}:parameter/sereno/${var.env}/host/instance_id",
              "arn:aws:ssm:${local.region}:${local.account_id}:parameter${local.release_public_key_parameter}",
            ]
          },
          # These actions have no resource-level permissions.
          {
            Sid      = "FollowCommands"
            Effect   = "Allow"
            Action   = ["ssm:GetCommandInvocation", "ssm:DescribeInstanceInformation", "ec2:DescribeInstances"]
            Resource = "*"
          },
          ], length(local.deployed_parameters) == 0 ? [] : [
          {
            Sid      = "RecordDeployedCommits"
            Effect   = "Allow"
            Action   = ["ssm:GetParameter", "ssm:PutParameter"]
            Resource = [for name in values(local.deployed_parameters) : "arn:aws:ssm:${local.region}:${local.account_id}:parameter${name}"]
          },
        ])
      })
    }
  } : {}

  # Who may touch the state: the founder (OrganizationAccountAccessRole in member accounts, the
  # applying principal in management) and the CI roles that run Terraform. Names, not role ARNs from
  # module outputs, so the bucket policy does not depend on the roles it protects.
  founder_role = "arn:aws:iam::${local.account_id}:role/OrganizationAccountAccessRole"
  state_principals = local.member ? concat(
    [local.founder_role],
    [for name, role in local.ci_roles : "arn:aws:iam::${local.account_id}:role/${name}" if role.state_access != "none"],
  ) : [data.aws_iam_session_context.current.issuer_arn]

  # tfstate: Terraform state of every root in the account. artifacts: releases and, in staging,
  # Caddy's certificates; it lives here so staging sessions never destroy it. artifacts-recovery: its
  # replica in the recovery region, where a recovery host installs releases while us-east-1 is lost
  # (infra/envs/recovery). tfstate-recovery: that recovery root's state, also in the recovery region, so a
  # recovery needs nothing from us-east-1. A null region is the provider's.
  recovery_region = "us-east-2"
  buckets = merge(
    { tfstate = { noncurrent_days = 90, region = null } },
    local.member ? {
      artifacts            = { noncurrent_days = 30, region = null }
      "artifacts-recovery" = { noncurrent_days = 30, region = local.recovery_region }
      "tfstate-recovery"   = { noncurrent_days = 90, region = local.recovery_region }
    } : {},
  )
  bucket_names = { for key, _ in local.buckets : key => "sereno-${key}-${local.account_id}" }

  # What a recovery host needs: releases, its own files (config/) and, in staging, Caddy's certificates.
  replicated_prefixes  = concat(["releases/", "config/"], var.env == "staging" ? ["caddy/"] : [])
  replication_role_arn = "arn:aws:iam::${local.account_id}:role/sereno-artifacts-replication"
}

# SSE-S3: the state holds identifiers, not secrets (CKV_SERENO_1), so a customer managed key adds
# no protection for its monthly cost.
resource "aws_s3_bucket" "this" {
  #checkov:skip=CKV_AWS_18:Server access logs need a dedicated log bucket; CloudTrail records the API calls (ADR 0011)
  #checkov:skip=CKV2_AWS_62:Nothing consumes bucket events
  #checkov:skip=CKV_AWS_144:The artifacts bucket replicates to artifacts-recovery; the state is rebuilt from the repository if the region is lost
  #checkov:skip=CKV_AWS_145:SSE-S3 by design: the state holds identifiers, not secrets, and releases are public build outputs
  for_each = local.buckets

  region        = each.value.region
  bucket        = local.bucket_names[each.key]
  force_destroy = false
  # Nothing here needs to outlive a deletion by policy: releases are rebuilt from the repository.
  object_lock_enabled = false

  lifecycle {
    prevent_destroy = true
  }
}

resource "aws_s3_bucket_versioning" "this" {
  for_each = aws_s3_bucket.this

  region = each.value.region
  bucket = each.value.id

  versioning_configuration {
    status = "Enabled"
  }
}

resource "aws_s3_bucket_server_side_encryption_configuration" "this" {
  for_each = aws_s3_bucket.this

  region = each.value.region
  bucket = each.value.id

  rule {
    apply_server_side_encryption_by_default {
      sse_algorithm = "AES256"
    }
  }
}

resource "aws_s3_bucket_public_access_block" "this" {
  for_each = aws_s3_bucket.this

  region = each.value.region
  bucket = each.value.id

  block_public_acls       = true
  block_public_policy     = true
  ignore_public_acls      = true
  restrict_public_buckets = true
}

resource "aws_s3_bucket_ownership_controls" "this" {
  for_each = aws_s3_bucket.this

  region = each.value.region
  bucket = each.value.id

  rule {
    object_ownership = "BucketOwnerEnforced"
  }
}

resource "aws_s3_bucket_policy" "this" {
  for_each = aws_s3_bucket.this

  region = each.value.region
  bucket = each.value.id
  policy = jsonencode({
    Version = "2012-10-17"
    Statement = concat(
      [{
        Sid       = "DenyInsecureTransport"
        Effect    = "Deny"
        Principal = "*"
        Action    = "s3:*"
        Resource  = ["arn:aws:s3:::${local.bucket_names[each.key]}", "arn:aws:s3:::${local.bucket_names[each.key]}/*"]
        Condition = {
          Bool = { "aws:SecureTransport" = "false" }
        }
      }],
      # If this ever locks everyone out, a root session from the management account deletes it:
      # https://docs.aws.amazon.com/IAM/latest/UserGuide/id_root-user-privileged-task.html
      contains(["tfstate", "tfstate-recovery"], each.key) ? [{
        Sid       = "DenyAllButTerraform"
        Effect    = "Deny"
        Principal = "*"
        Action    = "s3:*"
        Resource  = ["arn:aws:s3:::${local.bucket_names[each.key]}", "arn:aws:s3:::${local.bucket_names[each.key]}/*"]
        Condition = {
          ArnNotEquals = { "aws:PrincipalArn" = local.state_principals }
        }
      }] : [],
      # A release is what the hosts run: only the deploy role writes one, and the founder by hand. The
      # hosts read releases and, in staging, back up Caddy's certificates outside releases/.
      each.key == "artifacts" ? [{
        Sid       = "OnlyDeployWritesReleases"
        Effect    = "Deny"
        Principal = "*"
        Action    = ["s3:PutObject*", "s3:DeleteObject*"]
        Resource  = "arn:aws:s3:::${local.bucket_names[each.key]}/releases/*"
        Condition = {
          ArnNotEquals = { "aws:PrincipalArn" = [local.founder_role, "arn:aws:iam::${local.account_id}:role/github-deploy"] }
        }
      }] : [],
      # Releases reach the replica only by replication; the founder may still place one by hand.
      each.key == "artifacts-recovery" ? [
        {
          Sid       = "OnlyReplicationWritesReleases"
          Effect    = "Deny"
          Principal = "*"
          Action    = ["s3:PutObject*", "s3:DeleteObject*"]
          Resource  = "arn:aws:s3:::${local.bucket_names[each.key]}/releases/*"
          Condition = {
            ArnNotEquals = { "aws:PrincipalArn" = [local.founder_role] }
          }
        },
        {
          Sid       = "OnlyTheReplicationRoleReplicates"
          Effect    = "Deny"
          Principal = "*"
          Action    = ["s3:ReplicateObject", "s3:ReplicateDelete", "s3:ReplicateTags"]
          Resource  = "arn:aws:s3:::${local.bucket_names[each.key]}/*"
          Condition = {
            ArnNotEquals = { "aws:PrincipalArn" = [local.replication_role_arn] }
          }
        },
      ] : [],
    )
  })

  depends_on = [aws_s3_bucket_public_access_block.this]
}

resource "aws_s3_bucket_lifecycle_configuration" "this" {
  for_each = aws_s3_bucket.this

  region = each.value.region
  bucket = each.value.id

  rule {
    id     = "expire-noncurrent-versions"
    status = "Enabled"

    filter {}

    noncurrent_version_expiration {
      noncurrent_days = local.buckets[each.key].noncurrent_days
    }

    abort_incomplete_multipart_upload {
      days_after_initiation = 7
    }
  }

  depends_on = [aws_s3_bucket_versioning.this]
}

# https://docs.aws.amazon.com/AmazonS3/latest/userguide/setting-repl-config-perm-overview.html
resource "aws_iam_role" "artifacts_replication" {
  count = local.member ? 1 : 0

  name = "sereno-artifacts-replication"
  assume_role_policy = jsonencode({
    Version = "2012-10-17"
    Statement = [{
      Effect    = "Allow"
      Principal = { Service = "s3.amazonaws.com" }
      Action    = "sts:AssumeRole"
      Condition = {
        StringEquals = { "aws:SourceAccount" = local.account_id }
        ArnLike      = { "aws:SourceArn" = local.artifacts_bucket_arn }
      }
    }]
  })
}

resource "aws_iam_role_policy" "artifacts_replication" {
  count = local.member ? 1 : 0

  name = "replicate-artifacts"
  role = aws_iam_role.artifacts_replication[0].id
  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        Sid      = "ReadReplicationConfiguration"
        Effect   = "Allow"
        Action   = ["s3:GetReplicationConfiguration", "s3:ListBucket"]
        Resource = local.artifacts_bucket_arn
      },
      {
        Sid      = "ReadSourceVersions"
        Effect   = "Allow"
        Action   = ["s3:GetObjectVersionForReplication", "s3:GetObjectVersionAcl", "s3:GetObjectVersionTagging"]
        Resource = [for prefix in local.replicated_prefixes : "${local.artifacts_bucket_arn}/${prefix}*"]
      },
      {
        Sid      = "WriteReplicas"
        Effect   = "Allow"
        Action   = ["s3:ReplicateObject", "s3:ReplicateDelete", "s3:ReplicateTags"]
        Resource = [for prefix in local.replicated_prefixes : "arn:aws:s3:::${local.bucket_names["artifacts-recovery"]}/${prefix}*"]
      },
    ]
  })
}

# Only objects written after this exists replicate; older ones need S3 Batch Replication (infra/README.md).
resource "aws_s3_bucket_replication_configuration" "artifacts" {
  count = local.member ? 1 : 0

  role   = local.replication_role_arn
  bucket = local.bucket_names["artifacts"]

  dynamic "rule" {
    for_each = local.replicated_prefixes

    content {
      id       = trimsuffix(rule.value, "/")
      priority = rule.key
      status   = "Enabled"

      filter {
        prefix = rule.value
      }

      delete_marker_replication {
        status = "Enabled"
      }

      destination {
        bucket        = "arn:aws:s3:::${local.bucket_names["artifacts-recovery"]}"
        storage_class = "STANDARD"
      }
    }
  }

  depends_on = [aws_s3_bucket_versioning.this, aws_iam_role_policy.artifacts_replication]
}

# The Namespace Admin key the rotation function uses; the operator loads its value (infra/README.md),
# so Terraform never sees it.
resource "aws_secretsmanager_secret" "temporal_rotator" {
  #checkov:skip=CKV_AWS_149:Secrets use the AWS managed key aws/secretsmanager (ADR 0006)
  #checkov:skip=CKV2_AWS_57:Temporal has no rotation hook for its own admin keys; it is rotated by hand and tracked with the expires-at tag
  count = local.member ? 1 : 0

  name        = "sereno/${var.env}/temporal/rotator-api-key"
  description = "Temporal Cloud Namespace Admin API key of the key rotation function"

  lifecycle {
    prevent_destroy = true
  }
}

# Signs every release (release.yml, full-cycle.sh) without a public transparency log: the hosts verify
# with its public key, published in SSM (scripts/deploy/verify-artifact.sh). About USD 1 a month.
resource "aws_kms_key" "release_signing" {
  #checkov:skip=CKV_AWS_7:AWS KMS does not rotate asymmetric keys
  count = local.member ? 1 : 0

  description              = "Signs the releases the ${var.env} hosts run"
  key_usage                = "SIGN_VERIFY"
  customer_master_key_spec = "ECC_NIST_P256"
  deletion_window_in_days  = 30
  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [
      # https://docs.aws.amazon.com/kms/latest/developerguide/key-policy-default.html
      {
        Sid       = "EnableIAMUserPermissions"
        Effect    = "Allow"
        Principal = { AWS = "arn:aws:iam::${local.account_id}:root" }
        Action    = "kms:*"
        Resource  = "*"
      },
      # cosign's AWS KMS signer reads the key's metadata and public key before it signs.
      {
        Sid       = "SignReleases"
        Effect    = "Allow"
        Principal = { AWS = "arn:aws:iam::${local.account_id}:role/github-deploy" }
        Action    = ["kms:Sign", "kms:GetPublicKey", "kms:DescribeKey"]
        Resource  = "*"
      },
      {
        Sid       = "DenySigningToOthers"
        Effect    = "Deny"
        Principal = { AWS = "*" }
        Action    = "kms:Sign"
        Resource  = "*"
        Condition = {
          ArnNotEquals = { "aws:PrincipalArn" = ["arn:aws:iam::${local.account_id}:role/github-deploy", local.founder_role] }
        }
      },
      # An explicit deny in the key policy binds every principal, AdministratorAccess roles included. It does
      # not cover what they can change outside the key: the SSM public key (the hosts' trust root) and the
      # artifacts bucket's policy.
      {
        Sid       = "DenyKeyDeletionExceptFounder"
        Effect    = "Deny"
        Principal = { AWS = "*" }
        Action    = ["kms:ScheduleKeyDeletion", "kms:DisableKey", "kms:PutKeyPolicy", "kms:UpdateAlias", "kms:DeleteAlias"]
        Resource  = "*"
        Condition = {
          ArnNotEquals = { "aws:PrincipalArn" = local.founder_role }
        }
      },
    ]
  })

  lifecycle {
    prevent_destroy = true
  }

  # KMS rejects a policy that names a role that does not exist yet.
  depends_on = [module.github_oidc]
}

resource "aws_kms_alias" "release_signing" {
  count = local.member ? 1 : 0

  name          = "alias/sereno-release-signing"
  target_key_id = aws_kms_key.release_signing[0].key_id
}

data "aws_kms_public_key" "release_signing" {
  count = local.member ? 1 : 0

  key_id = aws_kms_alias.release_signing[0].name
}

# The hosts' trust root for releases (scripts/deploy/verify-artifact.sh): public, so a plain String, read
# through AmazonSSMManagedInstanceCore's ssm:GetParameter.
resource "aws_ssm_parameter" "release_signing_public_key" {
  #checkov:skip=CKV2_AWS_34:A public key, not a secret
  count = local.member ? 1 : 0

  name        = local.release_public_key_parameter
  description = "Public key that verifies the ${var.env} releases"
  type        = "String"
  value       = data.aws_kms_public_key.release_signing[0].public_key_pem
}

# Terraform creates it; the deploy writes its value, which Terraform then leaves alone.
resource "aws_ssm_parameter" "deployed" {
  #checkov:skip=CKV2_AWS_34:A commit hash, not a secret
  for_each = local.member ? local.deployed_parameters : {}

  name        = each.value
  description = "Commit of the last ${each.key} release promoted in ${var.env}; none before the first"
  type        = "String"
  value       = "none"

  lifecycle {
    ignore_changes = [value]
  }
}

module "github_oidc" {
  source = "../modules/github-oidc"
  count  = local.member ? 1 : 0

  repository       = local.repository
  roles            = local.ci_roles
  state_bucket_arn = "arn:aws:s3:::${aws_s3_bucket.this["tfstate"].bucket}"
}

# ReadOnlyAccess reads object, item and log data. The plan role, reachable from any pull request, must
# not read Caddy's TLS private keys, table items, logs, Run Command output or instance consoles;
# neither Terraform's plan nor the staging sweep needs any of them.
resource "aws_iam_role_policy" "plan_denies" {
  count = local.member ? 1 : 0

  name = "deny-data-reads"
  role = "github-terraform-plan"
  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        Sid      = "DenyCaddyCertificates"
        Effect   = "Deny"
        Action   = ["s3:GetObject", "s3:GetObjectVersion"]
        Resource = [for key in ["artifacts", "artifacts-recovery"] : "arn:aws:s3:::${local.bucket_names[key]}/caddy/*"]
      },
      {
        Sid      = "DenyTableItems"
        Effect   = "Deny"
        Action   = ["dynamodb:GetItem", "dynamodb:BatchGetItem", "dynamodb:Query", "dynamodb:Scan", "dynamodb:GetRecords", "dynamodb:PartiQLSelect"]
        Resource = "*"
      },
      {
        Sid    = "DenyLogsAndConsoles"
        Effect = "Deny"
        Action = [
          "logs:GetLogEvents", "logs:FilterLogEvents", "logs:StartQuery", "logs:GetQueryResults",
          "logs:StartLiveTail", "logs:GetLogObject", "logs:GetLogRecord",
          "rds:DownloadDBLogFilePortion", "rds:DownloadCompleteDBLogFile",
          "ssm:GetCommandInvocation", "ssm:ListCommandInvocations",
          "ec2:GetConsoleOutput", "ec2:GetConsoleScreenshot",
        ]
        Resource = "*"
      },
    ]
  })

  depends_on = [module.github_oidc]
}
