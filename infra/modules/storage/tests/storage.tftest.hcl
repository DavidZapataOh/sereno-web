mock_provider "aws" {}

mock_provider "aws" {
  alias = "recovery"
}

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
  replicate   = false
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

run "noncurrent_versions_expire_in_35_days" {
  command = plan

  assert {
    condition = anytrue([
      for rule in aws_s3_bucket_lifecycle_configuration.documents.rule :
      rule.status == "Enabled" && one(rule.noncurrent_version_expiration).noncurrent_days == 35 if length(rule.noncurrent_version_expiration) > 0
    ])
    error_message = "Noncurrent versions must expire after 35 days so erasure reaches every version."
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

run "staging_replicates_nothing" {
  command = plan

  assert {
    condition = (
      length(aws_s3_bucket.recovery) == 0
      && length(aws_s3_bucket_replication_configuration.documents) == 0
      && length(aws_iam_role.replication) == 0
    )
    error_message = "Staging has no recovery-region keys, so its documents stay in one region."
  }
}

run "prod_replicates_documents_to_the_recovery_region" {
  command = plan

  variables {
    env                  = "prod"
    stack                = "prod"
    kms_key_arn          = "arn:aws:kms:us-east-1:111111111111:key/mrk-0f1e2d3c4b5a69788796a5b4c3d2e1f0"
    recovery_kms_key_arn = "arn:aws:kms:us-east-2:111111111111:key/mrk-0f1e2d3c4b5a69788796a5b4c3d2e1f0"
    replicate            = true
  }

  assert {
    condition     = aws_s3_bucket.recovery[0].bucket == "sereno-prod-documents-recovery-111111111111" && !aws_s3_bucket.recovery[0].force_destroy
    error_message = "The replica bucket is sereno-<stack>-documents-recovery-<account_id>, and prod never force-destroys it."
  }

  assert {
    condition = (
      one(aws_s3_bucket_replication_configuration.documents[0].rule).status == "Enabled"
      && one(one(aws_s3_bucket_replication_configuration.documents[0].rule).delete_marker_replication).status == "Enabled"
      && one(one(one(aws_s3_bucket_replication_configuration.documents[0].rule).source_selection_criteria).sse_kms_encrypted_objects).status == "Enabled"
      && one(one(one(aws_s3_bucket_replication_configuration.documents[0].rule).destination).encryption_configuration).replica_kms_key_id == var.recovery_kms_key_arn
    )
    error_message = "Every KMS-encrypted object and every delete marker must replicate, encrypted with the objects key's replica."
  }

  assert {
    condition = (
      one(one(aws_s3_bucket_server_side_encryption_configuration.recovery[0].rule).apply_server_side_encryption_by_default).kms_master_key_id == var.recovery_kms_key_arn
      && one(aws_s3_bucket_versioning.recovery[0].versioning_configuration).status == "Enabled"
      && aws_s3_bucket_public_access_block.recovery[0].restrict_public_buckets
      && one(aws_s3_bucket_ownership_controls.recovery[0].rule).object_ownership == "BucketOwnerEnforced"
    )
    error_message = "The replica bucket is versioned, encrypted with the objects key's replica, private and owner-enforced."
  }

  assert {
    condition = anytrue([
      for s in jsondecode(aws_s3_bucket_policy.recovery[0].policy).Statement :
      s.Effect == "Deny" && s.Condition.Bool["aws:SecureTransport"] == "false"
    ])
    error_message = "The replica bucket must deny requests that do not use TLS."
  }

  assert {
    condition = anytrue([
      for rule in aws_s3_bucket_lifecycle_configuration.recovery[0].rule :
      rule.status == "Enabled" && one(rule.noncurrent_version_expiration).noncurrent_days == 35 if length(rule.noncurrent_version_expiration) > 0
    ])
    error_message = "Replica versions must expire 35 days after a deletion, as the source's do."
  }

  assert {
    condition = (
      aws_s3_bucket.recovery[0].object_lock_enabled
      && one(one(aws_s3_bucket_object_lock_configuration.recovery[0].rule).default_retention).mode == "COMPLIANCE"
      && one(one(aws_s3_bucket_object_lock_configuration.recovery[0].rule).default_retention).days == 35
    )
    error_message = "Prod replicas are locked in compliance mode for 35 days."
  }
}

run "replication_role_reads_the_source_and_writes_only_replicas" {
  command = plan

  variables {
    env                  = "prod"
    stack                = "prod"
    recovery_kms_key_arn = "arn:aws:kms:us-east-2:111111111111:key/mrk-0f1e2d3c4b5a69788796a5b4c3d2e1f0"
    replicate            = true
  }

  assert {
    condition     = jsondecode(aws_iam_role.replication[0].assume_role_policy).Statement[0].Principal.Service == "s3.amazonaws.com"
    error_message = "Only S3 may assume the replication role."
  }

  assert {
    condition = alltrue([
      for s in jsondecode(aws_iam_role_policy.replication[0].policy).Statement :
      s.Effect == "Allow" && !contains(flatten([s.Action]), "s3:*") && !contains(flatten([s.Action]), "kms:*") &&
      (!anytrue([for a in flatten([s.Action]) : startswith(a, "kms:")]) || can(s.Condition.StringEquals["kms:ViaService"]))
    ])
    error_message = "The replication role gets only named actions, and uses each key only through S3."
  }

  assert {
    condition = anytrue([
      for s in jsondecode(aws_iam_role_policy.replication[0].policy).Statement :
      contains(flatten([s.Action]), "s3:ReplicateDelete") && s.Resource == "arn:aws:s3:::sereno-prod-documents-recovery-111111111111/*"
    ])
    error_message = "Replicated deletions may land only in the replica bucket."
  }
}

run "staging_drill_replica_is_not_locked" {
  command = plan

  variables {
    recovery_kms_key_arn = "arn:aws:kms:us-east-2:111111111111:key/mrk-0f1e2d3c4b5a69788796a5b4c3d2e1f0"
    replicate            = true
  }

  assert {
    condition     = !aws_s3_bucket.recovery[0].object_lock_enabled && length(aws_s3_bucket_object_lock_configuration.recovery) == 0 && aws_s3_bucket.recovery[0].force_destroy
    error_message = "A staging replica must be removable with its contents when the session ends."
  }
}

run "replication_needs_the_recovery_key" {
  command = plan

  variables {
    replicate = true
  }

  expect_failures = [var.recovery_kms_key_arn]
}
