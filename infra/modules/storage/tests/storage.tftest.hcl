mock_provider "aws" {}

override_data {
  target = data.aws_caller_identity.current
  values = {
    account_id = "111111111111"
  }
}

variables {
  env         = "staging"
  stack       = "staging"
  kms_key_arn = "arn:aws:kms:us-east-1:111111111111:key/0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0"
}

run "sse_kms_with_bucket_key" {
  command = plan

  assert {
    condition = (
      one(aws_s3_bucket_server_side_encryption_configuration.documents.rule).bucket_key_enabled
      && one(one(aws_s3_bucket_server_side_encryption_configuration.documents.rule).apply_server_side_encryption_by_default).sse_algorithm == "aws:kms"
      && one(one(aws_s3_bucket_server_side_encryption_configuration.documents.rule).apply_server_side_encryption_by_default).kms_master_key_id == var.kms_key_arn
    )
    error_message = "Objects must be encrypted with the objects key and use a bucket key."
  }
}

run "versioned" {
  command = plan

  assert {
    condition     = one(aws_s3_bucket_versioning.documents.versioning_configuration).status == "Enabled"
    error_message = "Versioning must be enabled."
  }
}

run "noncurrent_versions_expire_in_30_days" {
  command = plan

  assert {
    condition = anytrue([
      for rule in aws_s3_bucket_lifecycle_configuration.documents.rule :
      rule.status == "Enabled" && one(rule.noncurrent_version_expiration).noncurrent_days == 30 if length(rule.noncurrent_version_expiration) > 0
    ])
    error_message = "Noncurrent versions must expire after 30 days so erasure reaches every version."
  }
}

run "public_access_blocked" {
  command = plan

  assert {
    condition = (
      aws_s3_bucket_public_access_block.documents.block_public_acls
      && aws_s3_bucket_public_access_block.documents.block_public_policy
      && aws_s3_bucket_public_access_block.documents.ignore_public_acls
      && aws_s3_bucket_public_access_block.documents.restrict_public_buckets
    )
    error_message = "All four public access block settings must be on."
  }
}

run "owner_enforced" {
  command = plan

  assert {
    condition     = one(aws_s3_bucket_ownership_controls.documents.rule).object_ownership == "BucketOwnerEnforced"
    error_message = "ACLs must be disabled with BucketOwnerEnforced."
  }
}

run "tls_only" {
  command = plan

  assert {
    condition = anytrue([
      for s in jsondecode(aws_s3_bucket_policy.documents.policy).Statement :
      s.Effect == "Deny" && s.Condition.Bool["aws:SecureTransport"] == "false"
    ])
    error_message = "The bucket policy must deny requests that do not use TLS."
  }
}

run "named_by_purpose_and_account" {
  command = plan

  assert {
    condition     = aws_s3_bucket.documents.bucket == "sereno-staging-documents-111111111111"
    error_message = "Bucket names must be sereno-<stack>-<purpose>-<account_id>."
  }
}

run "prod_never_force_destroys" {
  command = plan

  variables {
    env   = "prod"
    stack = "prod"
  }

  assert {
    condition     = !aws_s3_bucket.documents.force_destroy
    error_message = "Prod buckets must never force-destroy."
  }
}

run "staging_force_destroys" {
  command = plan

  assert {
    condition     = aws_s3_bucket.documents.force_destroy
    error_message = "Staging buckets must be removable with their contents."
  }
}
