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
  # the staging workflow on main also applies: it brings sessions up and down.
  apply_workflows = concat(
    [".github/workflows/infra.yml@refs/heads/main"],
    var.env == "staging" ? [".github/workflows/staging.yml@refs/heads/main"] : [],
  )
  # Releases are built and signed by release.yml, which the deploy workflows call; in staging the
  # drills also deploy.
  deploy_workflows = concat(
    [for w in ["release", "deploy-api", "deploy-worker"] : ".github/workflows/${w}.yml@refs/heads/main"],
    var.env == "staging" ? [for w in ["canary-drill", "migration-drill"] : ".github/workflows/${w}.yml@refs/heads/main"] : [],
  )
  artifacts_bucket_arn = "arn:aws:s3:::sereno-artifacts-${local.account_id}"
  region               = data.aws_region.current.region

  ci_roles = local.member ? {
    github-terraform-plan = {
      subjects     = ["pull_request", "ref:refs/heads/main"]
      workflows    = []
      policy_arns  = ["arn:aws:iam::aws:policy/ReadOnlyAccess"]
      policy       = null
      state_access = "read"
    }
    github-terraform-apply = {
      subjects     = ["ref:refs/heads/main"]
      workflows    = local.apply_workflows
      policy_arns  = ["arn:aws:iam::aws:policy/AdministratorAccess"]
      policy       = null
      state_access = "write"
    }
    # Publishes releases and runs sereno-deploy on the host; never touches the state.
    github-deploy = {
      subjects     = ["ref:refs/heads/main"]
      workflows    = local.deploy_workflows
      policy_arns  = []
      state_access = "none"
      policy = jsonencode({
        Version = "2012-10-17"
        Statement = [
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
            Sid      = "FindTheHost"
            Effect   = "Allow"
            Action   = "ssm:GetParameter"
            Resource = "arn:aws:ssm:${local.region}:${local.account_id}:parameter/sereno/${var.env}/host/instance_id"
          },
          # These actions have no resource-level permissions.
          {
            Sid      = "FollowCommands"
            Effect   = "Allow"
            Action   = ["ssm:GetCommandInvocation", "ssm:DescribeInstanceInformation", "ec2:DescribeInstances"]
            Resource = "*"
          },
        ]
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
  # Caddy's certificates; it lives here so staging sessions never destroy it.
  buckets = merge(
    { tfstate = { noncurrent_days = 90 } },
    local.member ? { artifacts = { noncurrent_days = 30 } } : {},
  )
  bucket_names = { for key, _ in local.buckets : key => "sereno-${key}-${local.account_id}" }
}

# SSE-S3: the state holds identifiers, not secrets (CKV_SERENO_1), so a customer managed key adds
# no protection for its monthly cost.
resource "aws_s3_bucket" "this" {
  #checkov:skip=CKV_AWS_18:Server access logs need a dedicated log bucket; CloudTrail records the API calls (ADR 0011)
  #checkov:skip=CKV2_AWS_62:Nothing consumes bucket events
  #checkov:skip=CKV_AWS_144:Versioned in one region; the state and releases are rebuilt from the repository if the region is lost
  #checkov:skip=CKV_AWS_145:SSE-S3 by design: the state holds identifiers, not secrets, and releases are public build outputs
  for_each = local.buckets

  bucket        = local.bucket_names[each.key]
  force_destroy = false

  lifecycle {
    prevent_destroy = true
  }
}

resource "aws_s3_bucket_versioning" "this" {
  for_each = aws_s3_bucket.this

  bucket = each.value.id

  versioning_configuration {
    status = "Enabled"
  }
}

resource "aws_s3_bucket_server_side_encryption_configuration" "this" {
  for_each = aws_s3_bucket.this

  bucket = each.value.id

  rule {
    apply_server_side_encryption_by_default {
      sse_algorithm = "AES256"
    }
  }
}

resource "aws_s3_bucket_public_access_block" "this" {
  for_each = aws_s3_bucket.this

  bucket = each.value.id

  block_public_acls       = true
  block_public_policy     = true
  ignore_public_acls      = true
  restrict_public_buckets = true
}

resource "aws_s3_bucket_ownership_controls" "this" {
  for_each = aws_s3_bucket.this

  bucket = each.value.id

  rule {
    object_ownership = "BucketOwnerEnforced"
  }
}

resource "aws_s3_bucket_policy" "this" {
  for_each = aws_s3_bucket.this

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
      each.key == "tfstate" ? [{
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
    )
  })

  depends_on = [aws_s3_bucket_public_access_block.this]
}

resource "aws_s3_bucket_lifecycle_configuration" "this" {
  for_each = aws_s3_bucket.this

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
        Resource = "arn:aws:s3:::${local.bucket_names["artifacts"]}/caddy/*"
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
