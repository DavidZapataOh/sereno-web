variable "env" {
  description = "Environment: prod keeps its vaults and recovery points; staging's go with the session."
  type        = string

  validation {
    condition     = contains(["prod", "staging"], var.env)
    error_message = "env must be prod or staging."
  }
}

variable "db_instance_arn" {
  description = "ARN of the RDS instance: continuous backup (PITR) and a daily snapshot."
  type        = string
}

variable "keystore_table_arn" {
  description = "ARN of the key store table: a daily backup."
  type        = string
}

variable "kms_key_arn" {
  description = "ARN of the db KMS key that encrypts the primary vault."
  type        = string
}

variable "replicate" {
  description = "Copy the daily backups to the recovery region (us-east-2); needs recovery_kms_key_arn."
  type        = bool
}

variable "recovery_kms_key_arn" {
  description = "ARN of the db key's replica in the recovery region, which encrypts the recovery vault and its copies."
  type        = string
  default     = null

  validation {
    condition     = !var.replicate || var.recovery_kms_key_arn != null
    error_message = "Copying to the recovery region needs the replica of the db key there."
  }
}

variable "lock" {
  description = "Lock the vaults with AWS Backup Vault Lock in compliance mode. Irreversible three days after the apply."
  type        = bool
}

variable "pitr_days" {
  description = "Days of point-in-time recovery and of the daily snapshots, and the primary vault's minimum retention when locked (its maximum is 35)."
  type        = number
  default     = 7

  # https://docs.aws.amazon.com/aws-backup/latest/devguide/point-in-time-recovery.html
  validation {
    condition     = var.pitr_days >= 1 && var.pitr_days <= 35
    error_message = "Continuous backups keep between 1 and 35 days."
  }
}

variable "copy_retention_days" {
  description = "Days the copies in the recovery region are kept."
  type        = number
  default     = 35

  # Vault Lock fails every copy job whose retention falls outside the recovery vault's 35 to 40 days.
  validation {
    condition     = var.copy_retention_days >= 1 && (!(var.lock && var.replicate) || (var.copy_retention_days >= 35 && var.copy_retention_days <= 40))
    error_message = "Copies are kept at least 1 day, and between 35 and 40 days in a locked recovery vault."
  }
}
