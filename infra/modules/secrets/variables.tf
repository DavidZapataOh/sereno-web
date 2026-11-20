variable "env" {
  description = "Environment: prod keeps deleted secrets recoverable for 30 days; staging deletes them at once."
  type        = string

  validation {
    condition     = contains(["prod", "staging"], var.env)
    error_message = "env must be prod or staging."
  }
}

variable "stack" {
  description = "Stack name used in secret and function names."
  type        = string
}

variable "rotation_lambda_zip" {
  description = "Path to the secret-rotation bootstrap.zip built by infra/scripts/build-lambda.sh."
  type        = string
}

variable "temporal_service_account_id" {
  description = "Temporal Cloud service account whose API keys the function rotates."
  type        = string
}

variable "temporal_rotator_secret_arn" {
  description = "ARN of the bootstrap secret holding the Namespace Admin API key the function uses to create and delete keys."
  type        = string

  validation {
    condition     = startswith(var.temporal_rotator_secret_arn, "arn:aws:secretsmanager:")
    error_message = "temporal_rotator_secret_arn must be a Secrets Manager secret ARN."
  }
}

variable "replica_region" {
  description = "Region where every secret keeps a replica, read there by a recovered stack; null keeps them in one region."
  type        = string
  default     = null
}
