variable "staging_account_id" {
  description = "ID of the sereno-staging member account."
  type        = string

  validation {
    condition     = can(regex("^[0-9]{12}$", var.staging_account_id))
    error_message = "staging_account_id must be a 12-digit AWS account ID."
  }
}

variable "enable_host" {
  description = "Run the Nitro Enclaves parent instance."
  type        = bool
  default     = false
}

variable "enable_latency_targets" {
  description = "Run the ICMP targets of the RIPE Atlas latency measurement in us-east-1 and sa-east-1."
  type        = bool
  default     = false
}
