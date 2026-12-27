data "aws_caller_identity" "current" {}

locals {
  is_prod    = var.env == "prod"
  account_id = data.aws_caller_identity.current.account_id

  descriptions = {
    db       = "RDS storage, snapshots and automated backups"
    objects  = "S3 documents and their replica"
    keystore = "Branch-key store of the hierarchical keyring"
  }
  # Backups copied to the recovery region must stay decryptable there.
  replicated = var.replicate ? toset(keys(local.descriptions)) : toset([])

  # https://docs.aws.amazon.com/kms/latest/developerguide/key-policy-default.html
  root_statement = {
    Sid       = "EnableIAMUserPermissions"
    Effect    = "Allow"
    Principal = { AWS = "arn:aws:iam::${local.account_id}:root" }
    Action    = "kms:*"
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

  policy = jsonencode({
    Version   = "2012-10-17"
    Statement = concat([local.root_statement], local.deletion_guard)
  })
}

resource "aws_kms_key" "this" {
  for_each = local.descriptions

  description              = "${var.env} ${each.value}"
  key_usage                = "ENCRYPT_DECRYPT"
  customer_master_key_spec = "SYMMETRIC_DEFAULT"
  enable_key_rotation      = true
  deletion_window_in_days  = local.is_prod ? 30 : 7
  multi_region             = var.replicate
  policy                   = local.policy

  tags = { component = "kms" }
}

resource "aws_kms_replica_key" "this" {
  for_each = local.replicated
  provider = aws.recovery

  description             = aws_kms_key.this[each.key].description
  primary_key_arn         = aws_kms_key.this[each.key].arn
  deletion_window_in_days = aws_kms_key.this[each.key].deletion_window_in_days
  policy                  = local.policy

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
