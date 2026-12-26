locals {
  issuer = "token.actions.githubusercontent.com"
  # job_workflow_ref carries names, not the immutable IDs of the sub claim: owner/repo/<path>@<ref>.
  repository_name = replace(var.repository, "/@[0-9]+/", "")

  policy_attachments = merge([
    for name, role in var.roles : { for arn in role.policy_arns : "${name}:${arn}" => { role = name, policy_arn = arn } }
  ]...)

  # The S3 backend's lock file is <key>.tflock next to the state:
  # https://developer.hashicorp.com/terraform/language/backend/s3#s3-bucket-permissions
  state_writes = {
    read  = ["${var.state_bucket_arn}/*.tflock"]
    write = ["${var.state_bucket_arn}/*"]
  }
}

# AWS validates GitHub's certificate through its own trust store, so no thumbprint is pinned:
# https://docs.github.com/en/actions/how-tos/secure-your-work/security-harden-deployments/oidc-in-aws
resource "aws_iam_openid_connect_provider" "github" {
  url            = "https://${local.issuer}"
  client_id_list = ["sts.amazonaws.com"]

  tags = {
    component = "github-oidc"
  }
}

resource "aws_iam_role" "this" {
  for_each = var.roles

  name                 = each.key
  max_session_duration = each.value.max_session_hours * 3600
  assume_role_policy = jsonencode({
    Version = "2012-10-17"
    Statement = [{
      Effect    = "Allow"
      Principal = { Federated = aws_iam_openid_connect_provider.github.arn }
      Action    = "sts:AssumeRoleWithWebIdentity"
      # job_workflow_ref is an IAM condition key for GitHub's provider:
      # https://docs.aws.amazon.com/IAM/latest/UserGuide/reference_policies_iam-condition-keys.html#github
      Condition = {
        StringEquals = merge(
          {
            "${local.issuer}:aud" = "sts.amazonaws.com"
            "${local.issuer}:sub" = [for s in each.value.subjects : "repo:${var.repository}:${s}"]
          },
          length(each.value.workflows) > 0 ? {
            "${local.issuer}:job_workflow_ref" = [for w in each.value.workflows : "${local.repository_name}/${w}"]
          } : {},
        )
      }
    }]
  })

  tags = {
    component = "github-oidc"
  }
}

resource "aws_iam_role_policy_attachment" "this" {
  for_each = local.policy_attachments

  role       = aws_iam_role.this[each.value.role].name
  policy_arn = each.value.policy_arn
}

resource "aws_iam_role_policy" "inline" {
  for_each = { for name, role in var.roles : name => role.policy if role.policy != null }

  name   = "permissions"
  role   = aws_iam_role.this[each.key].id
  policy = each.value
}

resource "aws_iam_role_policy" "state" {
  for_each = { for name, role in var.roles : name => role if role.state_access != "none" }

  name = "terraform-state-${each.value.state_access}"
  role = aws_iam_role.this[each.key].id
  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        Sid      = "ListState"
        Effect   = "Allow"
        Action   = "s3:ListBucket"
        Resource = var.state_bucket_arn
      },
      {
        Sid      = "ReadState"
        Effect   = "Allow"
        Action   = "s3:GetObject"
        Resource = "${var.state_bucket_arn}/*"
      },
      {
        Sid      = "WriteState"
        Effect   = "Allow"
        Action   = ["s3:PutObject", "s3:DeleteObject"]
        Resource = local.state_writes[each.value.state_access]
      },
    ]
  })
}
