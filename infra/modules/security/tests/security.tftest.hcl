mock_provider "aws" {}

override_data {
  target = data.aws_caller_identity.current
  values = {
    account_id = "111111111111"
  }
}

override_data {
  target = data.aws_region.current
  values = {
    region = "us-east-1"
  }
}

variables {
  stack = "prod"
}

run "guardduty_enabled_basic" {
  command = plan

  assert {
    condition     = aws_guardduty_detector.this[0].enable
    error_message = "The GuardDuty detector must be enabled."
  }

  assert {
    condition = {
      for k, f in aws_guardduty_detector_feature.this : k => f.status
      } == {
      S3_DATA_EVENTS         = "ENABLED"
      RDS_LOGIN_EVENTS       = "ENABLED"
      RUNTIME_MONITORING     = "ENABLED"
      EKS_AUDIT_LOGS         = "DISABLED"
      EBS_MALWARE_PROTECTION = "DISABLED"
      LAMBDA_NETWORK_LOGS    = "DISABLED"
    }
    error_message = "Besides the basic sources only S3 data events, RDS login events and EC2 Runtime Monitoring are on; every other feature is explicitly disabled."
  }

  assert {
    condition = {
      for c in aws_guardduty_detector_feature.this["RUNTIME_MONITORING"].additional_configuration : c.name => c.status
      } == { EC2_AGENT_MANAGEMENT = "ENABLED" } && alltrue([
        for k, f in aws_guardduty_detector_feature.this : length(f.additional_configuration) == 0 if k != "RUNTIME_MONITORING"
    ])
    error_message = "GuardDuty manages the EC2 agent; no other feature, and no ECS or EKS agent management, is configured."
  }
}

run "trail_management_events_validated" {
  command = plan

  assert {
    condition = (
      aws_cloudtrail.this[0].enable_log_file_validation
      && aws_cloudtrail.this[0].include_global_service_events
      && aws_cloudtrail.this[0].is_multi_region_trail
      && aws_cloudtrail.this[0].enable_logging
    )
    error_message = "The trail must be multi-region, log global service events and validate log files."
  }

  assert {
    condition = (
      length(aws_cloudtrail.this[0].event_selector) == 0
      && length(aws_cloudtrail.this[0].advanced_event_selector) == 0
      && length(aws_cloudtrail.this[0].insight_selector) == 0
    )
    error_message = "Only the default management events: no data events, no insights (they are billed)."
  }

  assert {
    condition     = aws_cloudtrail.this[0].s3_bucket_name == "sereno-prod-audit-111111111111"
    error_message = "The trail must deliver to the audit bucket."
  }
}

run "audit_bucket_private_tls_only" {
  command = plan

  assert {
    condition = (
      aws_s3_bucket_public_access_block.audit[0].block_public_acls
      && aws_s3_bucket_public_access_block.audit[0].block_public_policy
      && aws_s3_bucket_public_access_block.audit[0].ignore_public_acls
      && aws_s3_bucket_public_access_block.audit[0].restrict_public_buckets
    )
    error_message = "All four public access block settings must be on."
  }

  assert {
    condition = anytrue([
      for s in jsondecode(aws_s3_bucket_policy.audit[0].policy).Statement :
      s.Effect == "Deny" && s.Condition.Bool["aws:SecureTransport"] == "false"
    ])
    error_message = "The bucket policy must deny requests that do not use TLS."
  }

  assert {
    condition = (
      aws_s3_bucket.audit[0].bucket == "sereno-prod-audit-111111111111"
      && !aws_s3_bucket.audit[0].force_destroy
      && one(aws_s3_bucket_versioning.audit[0].versioning_configuration).status == "Enabled"
      && one(one(aws_s3_bucket_server_side_encryption_configuration.audit[0].rule).apply_server_side_encryption_by_default).sse_algorithm == "AES256"
    )
    error_message = "The audit bucket is named by purpose and account, versioned, SSE-S3 and never force-destroyed."
  }
}

run "trail_can_write_only_its_own_prefix" {
  command = plan

  assert {
    condition = anytrue([
      for s in jsondecode(aws_s3_bucket_policy.audit[0].policy).Statement :
      s.Effect == "Allow" && s.Principal.Service == "cloudtrail.amazonaws.com"
      && s.Action == "s3:PutObject"
      && s.Resource == "arn:aws:s3:::sereno-prod-audit-111111111111/AWSLogs/111111111111/*"
      && s.Condition.StringEquals["aws:SourceArn"] == "arn:aws:cloudtrail:us-east-1:111111111111:trail/sereno-prod-audit"
    ])
    error_message = "CloudTrail may write only AWSLogs/<account>/ and only for this trail."
  }
}

run "logs_expire_after_365_days" {
  command = plan

  assert {
    condition = anytrue([
      for rule in aws_s3_bucket_lifecycle_configuration.audit[0].rule :
      rule.status == "Enabled" && one(rule.expiration).days == 365
    ])
    error_message = "Audit logs must expire after 365 days."
  }
}

run "access_analyzer_account_scope" {
  command = plan

  assert {
    condition     = aws_accessanalyzer_analyzer.this[0].type == "ACCOUNT"
    error_message = "The analyzer must be account-scoped (external access findings are free)."
  }
}

run "staging_has_no_detection" {
  command = plan

  variables {
    stack = "staging"
  }

  assert {
    condition = (
      length(aws_guardduty_detector.this) == 0
      && length(aws_cloudtrail.this) == 0
      && length(aws_s3_bucket.audit) == 0
      && length(aws_accessanalyzer_analyzer.this) == 0
    )
    error_message = "Staging is ephemeral and holds no real data: nothing is created there."
  }
}
