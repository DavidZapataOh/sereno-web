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

output "enclave_key_arn" {
  description = "KMS key that only the attested enclave can use; null while the enclave is off."
  value       = one(aws_kms_key.enclave[*].arn)
}

output "postgres_endpoint" {
  description = "RDS PostgreSQL host name; null while the database is off."
  value       = one(aws_db_instance.smoke[*].address)
}

output "postgres_master_secret_arn" {
  description = "Secrets Manager secret that holds the master password; null while the database is off."
  value       = one(flatten(aws_db_instance.smoke[*].master_user_secret[*].secret_arn))
}

output "postgres_identifier" {
  description = "RDS instance identifier; null while the database is off."
  value       = one(aws_db_instance.smoke[*].identifier)
}

output "temporal_namespace_id" {
  description = "Temporal Cloud namespace ID (<name>.<account>); null while Temporal is off."
  value       = one(temporalcloud_namespace.smoke[*].id)
}

output "temporal_grpc_address" {
  description = "gRPC host:port that API key clients use for the namespace; null while Temporal is off."
  value       = one(temporalcloud_namespace.smoke[*].endpoints.grpc_address)
}
