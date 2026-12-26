output "key_arns" {
  description = "Primary key ARN by purpose: db, objects, keystore and enclave."
  value       = { for purpose, key in aws_kms_key.this : purpose => key.arn }
}

output "replica_key_arns" {
  description = "Recovery-region replica ARN by purpose: db, objects and keystore; empty when not replicated."
  value       = { for purpose, key in aws_kms_replica_key.this : purpose => key.arn }
}

output "alias_names" {
  description = "Alias name by purpose, alias/sereno/<purpose>."
  value       = { for purpose, alias in aws_kms_alias.this : purpose => alias.name }
}
