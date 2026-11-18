output "audit_bucket_name" {
  description = "Audit bucket that receives the CloudTrail logs; null outside prod."
  value       = one(aws_s3_bucket.audit[*].bucket)
}
