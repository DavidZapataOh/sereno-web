variable "env" {
  description = "Environment the restore test belongs to."
  type        = string

  validation {
    condition     = contains(["prod", "staging"], var.env)
    error_message = "env must be prod or staging."
  }
}

variable "vault_arn" {
  description = "ARN of the primary backup vault, the only one the test restores from."
  type        = string
}

variable "db_instance_arn" {
  description = "ARN of the RDS instance whose latest continuous or snapshot point the test restores."
  type        = string
}

variable "db_subnet_group_name" {
  description = "DB subnet group of the database, which the restored copy joins."
  type        = string
}

variable "db_security_group_id" {
  description = "Security group of the database, which admits the host and which the restored copy takes."
  type        = string
}

variable "host_instance_id" {
  description = "Instance id of the host that validates the restored copy."
  type        = string
}
