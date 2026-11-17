# No statement names the account root, so IAM policies cannot grant use of this key: only the
# administrator below can manage it and only the attested enclave, through the host role, can use it.
# https://docs.aws.amazon.com/kms/latest/developerguide/conditions-nitro-enclave.html
locals {
  admin_statement = {
    Sid       = "KeyAdministration"
    Effect    = "Allow"
    Principal = { AWS = ["arn:aws:iam::${var.staging_account_id}:role/OrganizationAccountAccessRole"] }
    # Explicit list: kms:CreateGrant and every cryptographic operation stay out.
    Action = [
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
    Resource  = "*"
    Condition = null
  }

  # KMS denies the request when it carries no attestation document, so the host role alone cannot use the key.
  enclave_statement = {
    Sid       = "EnclaveDataKey"
    Effect    = "Allow"
    Principal = { AWS = [one(aws_iam_role.host[*].arn)] }
    Action    = ["kms:GenerateDataKey", "kms:Decrypt"]
    Resource  = "*"
    Condition = {
      StringEqualsIgnoreCase = {
        "kms:RecipientAttestation:PCR0" = var.enclave_pcr0
        "kms:RecipientAttestation:PCR8" = var.enclave_pcr8
      }
    }
  }

  key_policy = {
    Version   = "2012-10-17"
    Statement = [local.admin_statement, local.enclave_statement]
  }
}

resource "aws_kms_key" "enclave" {
  count = var.enable_enclave ? 1 : 0

  description              = "Smoke enclave data key, usable only with an attested enclave"
  key_usage                = "ENCRYPT_DECRYPT"
  customer_master_key_spec = "SYMMETRIC_DEFAULT"
  enable_key_rotation      = true
  deletion_window_in_days  = 7
  # KMS rejects a null Condition, so null members are left out of the rendered policy.
  policy = jsonencode(merge(local.key_policy, {
    Statement = [for s in local.key_policy.Statement : { for k, v in s : k => v if v != null }]
  }))
}
