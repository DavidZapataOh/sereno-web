variable "env" {
  description = "Environment: prod keeps 7 days of PITR and deletion protection; staging is disposable."
  type        = string

  validation {
    condition     = contains(["prod", "staging"], var.env)
    error_message = "env must be prod or staging."
  }
}

variable "stack" {
  description = "Stack name used in resource names."
  type        = string
}

variable "subnet_ids" {
  description = "Private database subnets, in two zones as RDS requires."
  type        = list(string)

  validation {
    condition     = length(var.subnet_ids) >= 2
    error_message = "subnet_ids must list at least two subnets."
  }
}

variable "security_group_id" {
  description = "Database security group; it admits 5432 only from the host."
  type        = string
}

variable "az" {
  description = "Zone of the instance, the host's zone."
  type        = string
}

variable "kms_key_arn" {
  description = "ARN of the db KMS key that encrypts storage, snapshots and Performance Insights."
  type        = string
}

variable "engine_version" {
  description = "PostgreSQL major version; RDS applies minor upgrades on its own."
  type        = string
  default     = "18"
}

variable "instance_class" {
  description = "Instance class."
  type        = string
  default     = "db.t4g.small"
}

variable "allocated_storage" {
  description = "Initial gp3 storage in GB."
  type        = number
  default     = 20
}

variable "multi_az" {
  description = "Standby in a second zone."
  type        = bool
  default     = false
}

variable "restore_from_recovery_point" {
  description = "ARN of an AWS Backup recovery point of the database (an RDS snapshot, such as a copy in the recovery region) to restore the instance from; null starts it empty."
  type        = string
  default     = null

  validation {
    condition     = var.restore_from_recovery_point == null || can(regex("^arn:aws:rds:[a-z0-9-]+:[0-9]{12}:snapshot:awsbackup:[A-Za-z0-9-]+$", var.restore_from_recovery_point))
    error_message = "restore_from_recovery_point must be the ARN of an AWS Backup RDS snapshot."
  }
}
