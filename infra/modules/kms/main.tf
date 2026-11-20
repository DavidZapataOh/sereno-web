data "aws_caller_identity" "current" {}

locals {
  is_prod    = var.env == "prod"
  account_id = data.aws_caller_identity.current.account_id

  descriptions = {
    db       = "RDS storage, snapshots and automated backups"
    objects  = "S3 documents and their replica"
    keystore = "Branch-key store of the hierarchical keyring"
    enclave  = "Data key released only to the measured enclave image"
  }
  # Backups copied to the recovery region must stay decryptable there; the enclave key never leaves its region.
  recovery_purposes = toset(["db", "objects", "keystore"])
  replicated        = var.replicate ? local.recovery_purposes : toset([])

  # https://docs.aws.amazon.com/kms/latest/developerguide/key-policy-default.html
  root_statement = {
    Sid       = "EnableIAMUserPermissions"
    Effect    = "Allow"
    Principal = { AWS = "arn:aws:iam::${local.account_id}:root" }
    Action    = "kms:*"
    Resource  = "*"
  }

  # No statement names the account root, so IAM policies cannot grant use of this key until the
  # attestation-bound statement is added with the production image.
  # https://docs.aws.amazon.com/kms/latest/developerguide/conditions-nitro-enclave.html
  enclave_admin_statement = {
    Sid    = "KeyAdministration"
    Effect = "Allow"
    Principal = { AWS = [
      "arn:aws:iam::${local.account_id}:role/OrganizationAccountAccessRole",
      "arn:aws:iam::${local.account_id}:role/github-terraform-apply",
    ] }
    # Explicit list: kms:CreateGrant and every cryptographic operation stay out. Alias changes need the
    # key's own permission: https://docs.aws.amazon.com/kms/latest/developerguide/alias-access.html
    Action = [
      "kms:CreateAlias",
      "kms:UpdateAlias",
      "kms:DeleteAlias",
      "kms:DescribeKey",
      "kms:GetKeyPolicy",
      "kms:PutKeyPolicy",
      "kms:GetKeyRotationStatus",
      "kms:EnableKeyRotation",
      "kms:ListResourceTags",
      "kms:TagResource",
      "kms:UntagResource",
      "kms:UpdateKeyDescription",
      "kms:EnableKey",
      "kms:DisableKey",
      "kms:ScheduleKeyDeletion",
      "kms:CancelKeyDeletion",
    ]
    Resource = "*"
  }

  # The CI plan role refreshes the key without IAM delegation, so the key policy must let it read.
  enclave_reader_statement = {
    Sid       = "KeyRead"
    Effect    = "Allow"
    Principal = { AWS = "arn:aws:iam::${local.account_id}:role/github-terraform-plan" }
    Action    = ["kms:Describe*", "kms:Get*", "kms:List*"]
    Resource  = "*"
  }

  # Only the break-glass role may disable or delete a prod key.
  deletion_guard_statement = {
    Sid       = "DenyKeyDeletionExceptBreakGlass"
    Effect    = "Deny"
    Principal = { AWS = "*" }
    Action    = ["kms:ScheduleKeyDeletion", "kms:DisableKey"]
    Resource  = "*"
    Condition = {
      ArnNotEquals = { "aws:PrincipalArn" = var.break_glass_role_arn }
    }
  }

  deletion_guard = local.is_prod ? [local.deletion_guard_statement] : []

  policies = merge(
    { for purpose in local.recovery_purposes : purpose => jsonencode({
      Version   = "2012-10-17"
      Statement = concat([local.root_statement], local.deletion_guard)
    }) },
    { enclave = jsonencode({
      Version   = "2012-10-17"
      Statement = concat([local.enclave_admin_statement, local.enclave_reader_statement], local.deletion_guard)
    }) },
  )
}

resource "aws_kms_key" "this" {
  for_each = local.descriptions

  description              = "${var.env} ${each.value}"
  key_usage                = "ENCRYPT_DECRYPT"
  customer_master_key_spec = "SYMMETRIC_DEFAULT"
  enable_key_rotation      = true
  deletion_window_in_days  = local.is_prod ? 30 : 7
  multi_region             = contains(local.replicated, each.key)
  policy                   = local.policies[each.key]

  tags = { component = "kms" }
}

resource "aws_kms_replica_key" "this" {
  for_each = local.replicated
  provider = aws.recovery

  description             = aws_kms_key.this[each.key].description
  primary_key_arn         = aws_kms_key.this[each.key].arn
  deletion_window_in_days = aws_kms_key.this[each.key].deletion_window_in_days
  policy                  = local.policies[each.key]

  tags = { component = "kms" }
}

resource "aws_kms_alias" "this" {
  for_each = local.descriptions

  name          = "alias/sereno/${each.key}"
  target_key_id = aws_kms_key.this[each.key].key_id
}

# Aliases are not replicated with the keys, and a recovery in the other region finds its keys by name.
resource "aws_kms_alias" "recovery" {
  for_each = local.replicated
  provider = aws.recovery

  name          = "alias/sereno/${each.key}"
  target_key_id = aws_kms_replica_key.this[each.key].key_id
}
