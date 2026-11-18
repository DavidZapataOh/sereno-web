data "aws_caller_identity" "current" {}
data "aws_region" "current" {}

locals {
  prod       = var.stack == "prod"
  account_id = data.aws_caller_identity.current.account_id
  region     = data.aws_region.current.region
  trail_name = "sereno-${var.stack}-audit"
  audit      = "sereno-${var.stack}-audit-${local.account_id}"
  audit_arn  = "arn:aws:s3:::${local.audit}"
  trail_arn  = "arn:aws:cloudtrail:${local.region}:${local.account_id}:trail/${local.trail_name}"

  # Foundational detection (CloudTrail events, VPC flow logs, DNS logs) is always on. Everything below is explicit so a
  # new default of the service cannot add a charge unnoticed. S3 data events, RDS login events and EC2 Runtime Monitoring
  # with automated agent management are in the cost model; the rest has nothing to protect in the launch topology.
  guardduty_features = {
    S3_DATA_EVENTS         = "ENABLED"
    RDS_LOGIN_EVENTS       = "ENABLED"
    RUNTIME_MONITORING     = "ENABLED"
    EKS_AUDIT_LOGS         = "DISABLED"
    EBS_MALWARE_PROTECTION = "DISABLED"
    LAMBDA_NETWORK_LOGS    = "DISABLED"
  }
}

resource "aws_guardduty_detector" "this" {
  #checkov:skip=CKV2_AWS_3:The detector protects this single account; organization-wide enrolment is not used with two accounts (ADR 0011)
  count = local.prod ? 1 : 0

  enable = true

  tags = {
    Name      = "sereno-${var.stack}"
    component = "security"
  }
}

resource "aws_guardduty_detector_feature" "this" {
  for_each = local.prod ? local.guardduty_features : {}

  detector_id = aws_guardduty_detector.this[0].id
  name        = each.key
  status      = each.value

  dynamic "additional_configuration" {
    for_each = each.key == "RUNTIME_MONITORING" ? ["EC2_AGENT_MANAGEMENT"] : []

    content {
      name   = additional_configuration.value
      status = "ENABLED"
    }
  }
}

resource "aws_s3_bucket" "audit" {
  #checkov:skip=CKV_AWS_18:Server access logs would need a second log bucket; the trail itself records every management call on this bucket's account
  #checkov:skip=CKV2_AWS_62:Nothing consumes bucket events; the trail writes and auditors read
  #checkov:skip=CKV_AWS_144:The audit bucket is not replicated at launch: the trail keeps 365 days of logs in one region and replication is added with the recovery-region copies (ADR 0007) once the logs are needed for recovery
  #checkov:skip=CKV_AWS_145:Trail logs use SSE-S3 without KMS: no key policy to grant CloudTrail, no per-request KMS charge (ADR 0006)
  count = local.prod ? 1 : 0

  bucket        = local.audit
  force_destroy = false

  tags = {
    Name      = local.audit
    component = "security"
  }
}

resource "aws_s3_bucket_versioning" "audit" {
  count = local.prod ? 1 : 0

  bucket = aws_s3_bucket.audit[0].id

  versioning_configuration {
    status = "Enabled"
  }
}

resource "aws_s3_bucket_server_side_encryption_configuration" "audit" {
  count = local.prod ? 1 : 0

  bucket = aws_s3_bucket.audit[0].id

  rule {
    apply_server_side_encryption_by_default {
      sse_algorithm = "AES256"
    }
  }
}

resource "aws_s3_bucket_public_access_block" "audit" {
  count = local.prod ? 1 : 0

  bucket = aws_s3_bucket.audit[0].id

  block_public_acls       = true
  block_public_policy     = true
  ignore_public_acls      = true
  restrict_public_buckets = true
}

resource "aws_s3_bucket_ownership_controls" "audit" {
  count = local.prod ? 1 : 0

  bucket = aws_s3_bucket.audit[0].id

  rule {
    object_ownership = "BucketOwnerEnforced"
  }
}

resource "aws_s3_bucket_policy" "audit" {
  count = local.prod ? 1 : 0

  bucket = aws_s3_bucket.audit[0].id

  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        Sid       = "AWSCloudTrailAclCheck"
        Effect    = "Allow"
        Principal = { Service = "cloudtrail.amazonaws.com" }
        Action    = "s3:GetBucketAcl"
        Resource  = local.audit_arn
        Condition = {
          StringEquals = { "aws:SourceArn" = local.trail_arn }
        }
      },
      {
        Sid       = "AWSCloudTrailWrite"
        Effect    = "Allow"
        Principal = { Service = "cloudtrail.amazonaws.com" }
        Action    = "s3:PutObject"
        Resource  = "${local.audit_arn}/AWSLogs/${local.account_id}/*"
        Condition = {
          StringEquals = {
            "aws:SourceArn" = local.trail_arn
            "s3:x-amz-acl"  = "bucket-owner-full-control"
          }
        }
      },
      {
        Sid       = "DenyInsecureTransport"
        Effect    = "Deny"
        Principal = "*"
        Action    = "s3:*"
        Resource = [
          local.audit_arn,
          "${local.audit_arn}/*",
        ]
        Condition = {
          Bool = { "aws:SecureTransport" = "false" }
        }
      },
    ]
  })

  depends_on = [aws_s3_bucket_public_access_block.audit]
}

resource "aws_s3_bucket_lifecycle_configuration" "audit" {
  count = local.prod ? 1 : 0

  bucket = aws_s3_bucket.audit[0].id

  rule {
    id     = "expire-logs"
    status = "Enabled"

    filter {}

    expiration {
      days = var.log_retention_days
    }

    noncurrent_version_expiration {
      noncurrent_days = 30
    }

    abort_incomplete_multipart_upload {
      days_after_initiation = 7
    }
  }

  depends_on = [aws_s3_bucket_versioning.audit]
}

# The first copy of management events is free; data events, insights and a second trail are billed, so none is configured.
resource "aws_cloudtrail" "this" {
  #checkov:skip=CKV_AWS_35:Trail logs use SSE-S3 without KMS: no key policy to grant CloudTrail, no per-request KMS charge (ADR 0006)
  #checkov:skip=CKV2_AWS_10:CloudWatch Logs delivery is billed per GB ingested; the audit bucket is the single sink (ADR 0011)
  #checkov:skip=CKV_AWS_252:Nothing consumes log-delivery notifications; GuardDuty reads the events and the bucket keeps the files (ADR 0011)
  count = local.prod ? 1 : 0

  name                          = local.trail_name
  s3_bucket_name                = aws_s3_bucket.audit[0].bucket
  is_multi_region_trail         = true
  include_global_service_events = true
  enable_log_file_validation    = true
  enable_logging                = true

  tags = {
    component = "security"
  }

  depends_on = [aws_s3_bucket_policy.audit]
}

resource "aws_accessanalyzer_analyzer" "this" {
  count = local.prod ? 1 : 0

  analyzer_name = "sereno-${var.stack}"
  type          = "ACCOUNT"

  tags = {
    component = "security"
  }
}
