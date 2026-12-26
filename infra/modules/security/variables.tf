variable "stack" {
  description = "Stack name used in resource names. Detection runs only in prod: staging is ephemeral and holds no real data."
  type        = string
}

variable "log_retention_days" {
  description = "Days CloudTrail log files are kept in the audit bucket."
  type        = number
  default     = 365
}
