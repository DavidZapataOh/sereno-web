data "aws_caller_identity" "current" {}

locals {
  prod = var.env == "prod"
  # Name by purpose; the artifacts bucket (releases, certificates) is persistent and lives in bootstrap.
  buckets = {
    documents = "sereno-${var.stack}-documents-${data.aws_caller_identity.current.account_id}"
    recovery  = "sereno-${var.stack}-documents-recovery-${data.aws_caller_identity.current.account_id}"
  }

  tls_only = {
    for purpose, name in local.buckets : purpose => jsonencode({
      Version = "2012-10-17"
      Statement = [{
        Sid       = "DenyInsecureTransport"
        Effect    = "Deny"
        Principal = "*"
        Action    = "s3:*"
        Resource  = ["arn:aws:s3:::${name}", "arn:aws:s3:::${name}/*"]
        Condition = {
          Bool = { "aws:SecureTransport" = "false" }
        }
      }]
    })
  }
}

resource "aws_s3_bucket" "documents" {
  #checkov:skip=CKV_AWS_18:Server access logs need a dedicated log bucket that this stack does not provision (ADR 0007)
  #checkov:skip=CKV2_AWS_62:Nothing consumes bucket events; the API reads the bucket directly
  #checkov:skip=CKV_AWS_144:Replicated to us-east-2 where the stack has recovery-region keys (prod); staging is disposable
  bucket        = local.buckets.documents
  force_destroy = !local.prod

  tags = {
    Name      = local.buckets.documents
    component = "storage"
  }
}

resource "aws_s3_bucket_versioning" "documents" {
  bucket = aws_s3_bucket.documents.id

  versioning_configuration {
    status = "Enabled"
  }
}

resource "aws_s3_bucket_server_side_encryption_configuration" "documents" {
  bucket = aws_s3_bucket.documents.id

  rule {
    bucket_key_enabled = true

    apply_server_side_encryption_by_default {
      sse_algorithm     = "aws:kms"
      kms_master_key_id = var.kms_key_arn
    }
  }
}

resource "aws_s3_bucket_public_access_block" "documents" {
  bucket = aws_s3_bucket.documents.id

  block_public_acls       = true
  block_public_policy     = true
  ignore_public_acls      = true
  restrict_public_buckets = true
}

resource "aws_s3_bucket_ownership_controls" "documents" {
  bucket = aws_s3_bucket.documents.id

  rule {
    object_ownership = "BucketOwnerEnforced"
  }
}

resource "aws_s3_bucket_policy" "documents" {
  bucket = aws_s3_bucket.documents.id

  policy = local.tls_only.documents

  depends_on = [aws_s3_bucket_public_access_block.documents]
}

resource "aws_s3_bucket_lifecycle_configuration" "documents" {
  bucket = aws_s3_bucket.documents.id

  rule {
    id     = "expire-noncurrent-versions"
    status = "Enabled"

    filter {}

    noncurrent_version_expiration {
      noncurrent_days = var.noncurrent_version_days
    }

    abort_incomplete_multipart_upload {
      days_after_initiation = 7
    }
  }

  rule {
    id     = "remove-expired-delete-markers"
    status = "Enabled"

    filter {}

    expiration {
      expired_object_delete_marker = true
    }
  }

  depends_on = [aws_s3_bucket_versioning.documents]
}

# The replica in the recovery region (us-east-2), encrypted with the objects key's Multi-Region replica. Deletions
# replicate as delete markers and versions expire on the same 35 days, so an erased document leaves every copy
# within that time; prod's replicas are also locked in compliance mode for those 35 days.
# https://docs.aws.amazon.com/AmazonS3/latest/userguide/replication-config-for-kms-objects.html
resource "aws_s3_bucket" "recovery" {
  #checkov:skip=CKV_AWS_18:Server access logs need a dedicated log bucket that this stack does not provision (ADR 0007)
  #checkov:skip=CKV2_AWS_62:Nothing consumes bucket events; the replica is read only to recover
  #checkov:skip=CKV_AWS_144:This bucket is the cross-region replica
  count    = var.replicate ? 1 : 0
  provider = aws.recovery

  bucket              = local.buckets.recovery
  force_destroy       = !local.prod
  object_lock_enabled = local.prod

  tags = {
    Name      = local.buckets.recovery
    component = "storage"
  }
}

resource "aws_s3_bucket_versioning" "recovery" {
  count    = var.replicate ? 1 : 0
  provider = aws.recovery

  bucket = aws_s3_bucket.recovery[0].id

  versioning_configuration {
    status = "Enabled"
  }
}

resource "aws_s3_bucket_object_lock_configuration" "recovery" {
  count    = var.replicate && local.prod ? 1 : 0
  provider = aws.recovery

  bucket = aws_s3_bucket.recovery[0].id

  rule {
    default_retention {
      mode = "COMPLIANCE"
      days = var.noncurrent_version_days
    }
  }

  depends_on = [aws_s3_bucket_versioning.recovery]
}

resource "aws_s3_bucket_server_side_encryption_configuration" "recovery" {
  count    = var.replicate ? 1 : 0
  provider = aws.recovery

  bucket = aws_s3_bucket.recovery[0].id

  rule {
    bucket_key_enabled = true

    apply_server_side_encryption_by_default {
      sse_algorithm     = "aws:kms"
      kms_master_key_id = var.recovery_kms_key_arn
    }
  }
}

resource "aws_s3_bucket_public_access_block" "recovery" {
  count    = var.replicate ? 1 : 0
  provider = aws.recovery

  bucket = aws_s3_bucket.recovery[0].id

  block_public_acls       = true
  block_public_policy     = true
  ignore_public_acls      = true
  restrict_public_buckets = true
}

resource "aws_s3_bucket_ownership_controls" "recovery" {
  count    = var.replicate ? 1 : 0
  provider = aws.recovery

  bucket = aws_s3_bucket.recovery[0].id

  rule {
    object_ownership = "BucketOwnerEnforced"
  }
}

resource "aws_s3_bucket_policy" "recovery" {
  count    = var.replicate ? 1 : 0
  provider = aws.recovery

  bucket = aws_s3_bucket.recovery[0].id
  policy = local.tls_only.recovery

  depends_on = [aws_s3_bucket_public_access_block.recovery]
}

resource "aws_s3_bucket_lifecycle_configuration" "recovery" {
  count    = var.replicate ? 1 : 0
  provider = aws.recovery

  bucket = aws_s3_bucket.recovery[0].id

  rule {
    id     = "expire-noncurrent-versions"
    status = "Enabled"

    filter {}

    noncurrent_version_expiration {
      noncurrent_days = var.noncurrent_version_days
    }

    abort_incomplete_multipart_upload {
      days_after_initiation = 7
    }
  }

  rule {
    id     = "remove-expired-delete-markers"
    status = "Enabled"

    filter {}

    expiration {
      expired_object_delete_marker = true
    }
  }

  depends_on = [aws_s3_bucket_versioning.recovery]
}

resource "aws_iam_role" "replication" {
  count = var.replicate ? 1 : 0

  name = "sereno-${var.stack}-documents-replication"
  assume_role_policy = jsonencode({
    Version = "2012-10-17"
    Statement = [{
      Effect    = "Allow"
      Principal = { Service = "s3.amazonaws.com" }
      Action    = "sts:AssumeRole"
    }]
  })

  tags = {
    component = "storage"
  }
}

# With S3 Bucket Keys the encryption context is the bucket's ARN; object ARNs are kept for requests that turn the
# bucket key off. The key ARNs carry their regions, which name the S3 endpoint allowed to use each key.
# https://docs.aws.amazon.com/AmazonS3/latest/userguide/replication-config-for-kms-objects.html#bk-replication
resource "aws_iam_role_policy" "replication" {
  count = var.replicate ? 1 : 0

  name = "replicate-documents"
  role = aws_iam_role.replication[0].id
  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        Sid      = "ReadReplicationConfiguration"
        Effect   = "Allow"
        Action   = ["s3:GetReplicationConfiguration", "s3:ListBucket"]
        Resource = "arn:aws:s3:::${local.buckets.documents}"
      },
      {
        Sid    = "ReadSourceVersions"
        Effect = "Allow"
        Action = [
          "s3:GetObjectVersionForReplication",
          "s3:GetObjectVersionAcl",
          "s3:GetObjectVersionTagging",
          "s3:GetObjectRetention",
          "s3:GetObjectLegalHold",
        ]
        Resource = "arn:aws:s3:::${local.buckets.documents}/*"
      },
      {
        Sid      = "WriteReplicas"
        Effect   = "Allow"
        Action   = ["s3:ReplicateObject", "s3:ReplicateDelete", "s3:ReplicateTags"]
        Resource = "arn:aws:s3:::${local.buckets.recovery}/*"
      },
      {
        Sid      = "DecryptSource"
        Effect   = "Allow"
        Action   = "kms:Decrypt"
        Resource = var.kms_key_arn
        Condition = {
          StringEquals = { "kms:ViaService" = "s3.${split(":", var.kms_key_arn)[3]}.amazonaws.com" }
          StringLike   = { "kms:EncryptionContext:aws:s3:arn" = ["arn:aws:s3:::${local.buckets.documents}", "arn:aws:s3:::${local.buckets.documents}/*"] }
        }
      },
      {
        Sid      = "EncryptReplicas"
        Effect   = "Allow"
        Action   = ["kms:Encrypt", "kms:GenerateDataKey", "kms:Decrypt"]
        Resource = var.recovery_kms_key_arn
        Condition = {
          StringEquals = { "kms:ViaService" = "s3.${split(":", var.recovery_kms_key_arn)[3]}.amazonaws.com" }
          StringLike   = { "kms:EncryptionContext:aws:s3:arn" = ["arn:aws:s3:::${local.buckets.recovery}", "arn:aws:s3:::${local.buckets.recovery}/*"] }
        }
      },
    ]
  })
}

resource "aws_s3_bucket_replication_configuration" "documents" {
  count = var.replicate ? 1 : 0

  role   = aws_iam_role.replication[0].arn
  bucket = aws_s3_bucket.documents.id

  rule {
    id     = "recovery-region"
    status = "Enabled"

    filter {}

    delete_marker_replication {
      status = "Enabled"
    }

    source_selection_criteria {
      sse_kms_encrypted_objects {
        status = "Enabled"
      }
    }

    destination {
      bucket = aws_s3_bucket.recovery[0].arn

      encryption_configuration {
        replica_kms_key_id = var.recovery_kms_key_arn
      }
    }
  }

  depends_on = [aws_s3_bucket_versioning.documents, aws_s3_bucket_versioning.recovery, aws_iam_role_policy.replication]
}
