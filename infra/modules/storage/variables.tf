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
  description = "Days a noncurrent version is kept, here and in the replica, and prod's replicas stay locked; erasure on a user's request has to reach every version."
  type        = number
  default     = 35
}

variable "replicate" {
  description = "Replicate the documents to the recovery region (us-east-2); needs recovery_kms_key_arn."
  type        = bool
}

variable "recovery_kms_key_arn" {
  description = "ARN of the objects key's replica in the recovery region, which encrypts the replicas."
  type        = string
  default     = null

  validation {
    condition     = !var.replicate || var.recovery_kms_key_arn != null
    error_message = "Replicating to the recovery region needs the replica of the objects key there."
  }
}
