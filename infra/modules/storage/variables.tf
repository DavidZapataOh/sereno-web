variable "env" {
  description = "Environment: prod never force-destroys its buckets; staging is disposable."
  type        = string

  validation {
    condition     = contains(["prod", "staging"], var.env)
    error_message = "env must be prod or staging."
  }
}

variable "stack" {
  description = "Stack name used in bucket names."
  type        = string
}

variable "kms_key_arn" {
  description = "ARN of the objects KMS key that encrypts every object."
  type        = string
}

variable "noncurrent_version_days" {
  description = "Days a noncurrent version is kept; erasure on a user's request has to reach every version."
  type        = number
  default     = 30
}
