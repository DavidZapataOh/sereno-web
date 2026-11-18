data "aws_caller_identity" "current" {}

locals {
  prod = var.env == "prod"
  # Name by purpose; the artifacts bucket (releases, certificates) is persistent and lives in bootstrap.
  buckets = {
    documents = "sereno-${var.stack}-documents-${data.aws_caller_identity.current.account_id}"
  }
}

resource "aws_s3_bucket" "documents" {
  #checkov:skip=CKV_AWS_18:Server access logs need a dedicated log bucket that this stack does not provision (ADR 0007)
  #checkov:skip=CKV2_AWS_62:Nothing consumes bucket events; the API reads the bucket directly
  #checkov:skip=CKV_AWS_144:Replication to us-east-2 is configured with the recovery-region copies (ADR 0007)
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

  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [{
      Sid       = "DenyInsecureTransport"
      Effect    = "Deny"
      Principal = "*"
      Action    = "s3:*"
      Resource = [
        "arn:aws:s3:::${local.buckets.documents}",
        "arn:aws:s3:::${local.buckets.documents}/*",
      ]
      Condition = {
        Bool = { "aws:SecureTransport" = "false" }
      }
    }]
  })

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
