variable "env" {
  description = "Environment: prod has deletion protection; staging is disposable."
  type        = string

  validation {
    condition     = contains(["prod", "staging"], var.env)
    error_message = "env must be prod or staging."
  }
}

variable "kms_key_arn" {
  description = "ARN of the keystore KMS key that encrypts the table."
  type        = string
}
