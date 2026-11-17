output "host_instance_id" {
  description = "Nitro Enclaves parent instance ID; null while the host is off."
  value       = one(aws_instance.host[*].id)
}

output "host_role_arn" {
  description = "IAM role of the host; null while the host is off."
  value       = one(aws_iam_role.host[*].arn)
}

output "artifacts_bucket" {
  description = "Bucket that carries images and enclave files to the host."
  value       = aws_s3_bucket.artifacts.bucket
}

output "latency_targets" {
  description = "Public IPv4 of each latency target by region; empty while the targets are off."
  value       = local.latency_targets
}
