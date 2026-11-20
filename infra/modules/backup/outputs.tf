output "vault_arn" {
  description = "ARN of the primary vault, sereno-<env>."
  value       = aws_backup_vault.primary.arn
}

output "vault_name" {
  description = "Name of the primary vault, sereno-<env>."
  value       = aws_backup_vault.primary.name
}

output "recovery_vault_arn" {
  description = "ARN of the recovery-region vault, sereno-<env>-recovery; null when backups are not copied there."
  value       = one(aws_backup_vault.recovery[*].arn)
}

output "backup_plan_id" {
  description = "ID of the backup plan."
  value       = aws_backup_plan.this.id
}

output "lock_min_retention_days" {
  description = "Vault Lock minimum retention of each vault (primary, recovery); null where the vault is not locked."
  value = {
    primary  = one(aws_backup_vault_lock_configuration.primary[*].min_retention_days)
    recovery = one(aws_backup_vault_lock_configuration.recovery[*].min_retention_days)
  }
}
