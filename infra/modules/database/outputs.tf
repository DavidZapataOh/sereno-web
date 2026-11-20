output "instance_arn" {
  description = "Instance ARN."
  value       = aws_db_instance.this.arn
}

output "identifier" {
  description = "Instance identifier, sereno-<stack>."
  value       = aws_db_instance.this.identifier
}

output "subnet_group_name" {
  description = "DB subnet group, which restored copies join."
  value       = aws_db_subnet_group.this.name
}

output "resource_id" {
  description = "Instance resource ID, the <id> in rds-db:connect ARNs."
  value       = aws_db_instance.this.resource_id
}

output "endpoint" {
  description = "Instance hostname, without the port."
  value       = aws_db_instance.this.address
}

output "port" {
  description = "PostgreSQL port."
  value       = aws_db_instance.this.port
}

output "db_name" {
  description = "Application database name."
  value       = aws_db_instance.this.db_name
}

output "master_secret_arn" {
  description = "Secrets Manager ARN of the RDS-managed master password."
  value       = aws_db_instance.this.master_user_secret[0].secret_arn
}

output "iam_db_user_api" {
  description = "Database user the API signs in as with IAM authentication."
  value       = "app_api"
}

output "iam_db_user_worker" {
  description = "Database user the workers sign in as with IAM authentication."
  value       = "app_worker"
}

output "iam_db_user_migrator" {
  description = "Database user migrations run as with IAM authentication."
  value       = "migrator"
}

output "kms_key_arn" {
  description = "Key that encrypts the instance."
  value       = aws_db_instance.this.kms_key_id
}

output "restored_from" {
  description = "Recovery point the instance was restored from; null when it started empty."
  value       = var.restore_from_recovery_point == null ? null : aws_db_instance.this.snapshot_identifier
}
