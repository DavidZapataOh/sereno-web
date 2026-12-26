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

variable "enable_enclave" {
  description = "Create the KMS key that only the attested smoke enclave can use; needs the host role."
  type        = bool
  default     = false

  validation {
    condition     = !var.enable_enclave || var.enable_host
    error_message = "enable_enclave requires enable_host: the key policy names the host role."
  }
}

variable "enclave_pcr0" {
  description = "PCR0 (SHA-384 of the enclave image file) the key policy requires, as 96 hex characters."
  type        = string
  default     = null

  validation {
    condition     = !var.enable_enclave || can(regex("^[0-9a-fA-F]{96}$", var.enclave_pcr0))
    error_message = "enclave_pcr0 must be 96 hex characters when enable_enclave is true."
  }
}

variable "enclave_pcr8" {
  description = "PCR8 (SHA-384 of the enclave image signing certificate) the key policy requires, as 96 hex characters."
  type        = string
  default     = null

  validation {
    condition     = !var.enable_enclave || can(regex("^[0-9a-fA-F]{96}$", var.enclave_pcr8))
    error_message = "enclave_pcr8 must be 96 hex characters when enable_enclave is true."
  }
}

variable "enable_postgres" {
  description = "Run the RDS PostgreSQL 18 instance with its subnet and parameter groups."
  type        = bool
  default     = false
}

variable "enable_temporal" {
  description = "Create the sereno-smoke Temporal Cloud namespace and the Secrets Manager secrets its worker reads; needs the host role."
  type        = bool
  default     = false

  validation {
    condition     = !var.enable_temporal || var.enable_host
    error_message = "enable_temporal requires enable_host: the worker runs on the host and its role reads the secrets."
  }
}
