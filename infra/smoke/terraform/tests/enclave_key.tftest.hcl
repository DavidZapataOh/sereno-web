mock_provider "aws" {}

# Never used here: every Temporal Cloud object is off, but the provider is configured anyway.
mock_provider "temporalcloud" {}

variables {
  staging_account_id = "111111111111"
  enable_host        = true
  enable_enclave     = true
  enclave_pcr0       = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f"
  enclave_pcr8       = "303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e4f505152535455565758595a5b5c5d5e5f"
}

run "enclave_key_requires_pcr0_and_pcr8" {
  assert {
    condition     = local.enclave_statement.Condition.StringEqualsIgnoreCase["kms:RecipientAttestation:PCR0"] == var.enclave_pcr0 && local.enclave_statement.Condition.StringEqualsIgnoreCase["kms:RecipientAttestation:PCR8"] == var.enclave_pcr8
    error_message = "The host role may use the key only when the attestation carries the expected PCR0 and PCR8."
  }

  assert {
    condition = aws_kms_key.enclave[0].policy == jsonencode(merge(local.key_policy, {
      Statement = [for s in local.key_policy.Statement : { for k, v in s : k => v if v != null }]
    })) && !strcontains(aws_kms_key.enclave[0].policy, "null")
    error_message = "The key must carry exactly the policy the other runs inspect, rendered without null members."
  }

  assert {
    condition     = toset(local.enclave_statement.Action) == toset(["kms:GenerateDataKey", "kms:Decrypt"]) && local.enclave_statement.Principal.AWS == [aws_iam_role.host[0].arn]
    error_message = "The enclave statement must grant only GenerateDataKey and Decrypt, and only to the host role."
  }
}

run "no_unconditional_crypto_for_host_role" {
  assert {
    condition = alltrue([
      for s in local.key_policy.Statement :
      !(contains(s.Principal.AWS, aws_iam_role.host[0].arn) && s.Condition == null)
    ])
    error_message = "Every statement that names the host role must carry a condition."
  }

  assert {
    condition = alltrue([
      for s in local.key_policy.Statement :
      !contains(s.Principal.AWS, aws_iam_role.host[0].arn) || (
        can(s.Condition.StringEqualsIgnoreCase["kms:RecipientAttestation:PCR0"]) &&
        can(s.Condition.StringEqualsIgnoreCase["kms:RecipientAttestation:PCR8"])
      )
    ])
    error_message = "Every statement that names the host role must require both PCR0 and PCR8 in the attestation."
  }
}

run "root_cannot_delegate_crypto" {
  assert {
    condition = alltrue([
      for s in local.key_policy.Statement :
      !anytrue([for p in s.Principal.AWS : endswith(p, ":root") || p == "*"])
    ])
    error_message = "No statement may name the account root or everyone; IAM policies must not be able to release the key."
  }
}

run "admin_cannot_use_key" {
  assert {
    condition = length(setsubtract(local.admin_statement.Action, [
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
    ])) == 0
    error_message = "The administrator may only run actions from the administration allowlist: no grants and no cryptographic operations."
  }
}

run "rejects_malformed_pcr0" {
  command = plan

  variables {
    enclave_pcr0 = "abc"
  }

  expect_failures = [var.enclave_pcr0]
}

run "enclave_requires_host" {
  command = plan

  variables {
    enable_host = false
  }

  expect_failures = [var.enable_enclave]
}

run "rotation_enabled" {
  assert {
    condition     = aws_kms_key.enclave[0].enable_key_rotation && aws_kms_key.enclave[0].deletion_window_in_days == 7 && aws_kms_key.enclave[0].key_usage == "ENCRYPT_DECRYPT" && aws_kms_key.enclave[0].customer_master_key_spec == "SYMMETRIC_DEFAULT"
    error_message = "The key must be symmetric, rotate automatically and have a 7-day deletion window."
  }
}
