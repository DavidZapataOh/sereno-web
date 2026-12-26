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

output "lock_retention_days" {
  description = "Vault Lock retention bounds of each vault (primary, recovery) as {min, max}; null where the vault is not locked."
  value = {
    primary  = var.lock ? local.lock_retention_days.primary : null
    recovery = var.lock && var.replicate ? local.lock_retention_days.recovery : null
  }
}

output "role_arn" {
  description = "Role AWS Backup runs this stack's backup, copy and restore jobs as."
  value       = aws_iam_role.backup.arn
}
