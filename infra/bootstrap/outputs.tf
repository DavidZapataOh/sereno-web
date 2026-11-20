output "state_bucket_name" {
  description = "Terraform state bucket of the account; every root's backend uses it."
  value       = aws_s3_bucket.this["tfstate"].bucket
}

output "artifacts_bucket_name" {
  description = "Persistent artifacts bucket (releases/, caddy/); null in management."
  value       = try(aws_s3_bucket.this["artifacts"].bucket, null)
}

output "artifacts_bucket_arn" {
  description = "ARN of the artifacts bucket; null in management."
  value       = try("arn:aws:s3:::${aws_s3_bucket.this["artifacts"].bucket}", null)
}

output "artifacts_replica_bucket_name" {
  description = "Replica of the artifacts bucket in the recovery region (us-east-2), which the recovery root reads; null in management."
  value       = try(aws_s3_bucket.this["artifacts-recovery"].bucket, null)
}

output "recovery_state_bucket_name" {
  description = "State bucket of infra/envs/recovery, in the recovery region (us-east-2); null in management."
  value       = try(aws_s3_bucket.this["tfstate-recovery"].bucket, null)
}

output "temporal_rotator_secret_arn" {
  description = "ARN of the Temporal rotator key secret, for the secrets module; null in management."
  value       = one(aws_secretsmanager_secret.temporal_rotator[*].arn)
}

output "ci_role_arns" {
  description = "ARN of each CI role, by name; empty in management."
  value       = try(module.github_oidc[0].role_arns, {})
}
