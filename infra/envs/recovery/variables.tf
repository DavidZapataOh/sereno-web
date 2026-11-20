variable "assume_role_arn" {
  description = "OrganizationAccountAccessRole of the environment's account, assumed from the management account. Null in CI, where the OIDC role is already in the account."
  type        = string
  default     = null

  validation {
    condition     = var.assume_role_arn == null || can(regex("^arn:aws:iam::[0-9]{12}:role/OrganizationAccountAccessRole$", var.assume_role_arn))
    error_message = "assume_role_arn must be a member account's OrganizationAccountAccessRole."
  }
}

variable "environment" {
  description = "Environment to recover: its data, keys, secrets and hostnames."
  type        = string

  validation {
    condition     = contains(["prod", "staging"], var.environment)
    error_message = "environment must be prod or staging."
  }
}

variable "region" {
  description = "Recovery region, where the environment's backups are copied and its keys and secrets replicated."
  type        = string
  default     = "us-east-2"

  validation {
    condition     = var.region != "us-east-1"
    error_message = "us-east-1 is the primary region; the recovery runs elsewhere."
  }
}

variable "recovery_point_arn" {
  description = "Database recovery point copied to the recovery region: the RDS snapshot ARN of the copy in sereno-<environment>-recovery."
  type        = string

  validation {
    condition     = can(regex("^arn:aws:rds:${var.region}:[0-9]{12}:snapshot:awsbackup:[A-Za-z0-9-]+$", var.recovery_point_arn))
    error_message = "recovery_point_arn must be an AWS Backup RDS snapshot in the recovery region."
  }
}

variable "cidr" {
  description = "VPC CIDR block of the recovery stack."
  type        = string
  default     = "10.40.0.0/16"
}

variable "cloudflare_zone_id" {
  description = "Cloudflare zone id of sereno.finance (TF_VAR_cloudflare_zone_id)."
  type        = string
}

variable "release_signing_public_key" {
  description = "PEM public key of the environment's release signing key; the host verifies releases with it. Public, not a secret."
  type        = string

  validation {
    condition     = startswith(var.release_signing_public_key, "-----BEGIN PUBLIC KEY-----")
    error_message = "release_signing_public_key must be a PEM public key."
  }
}

variable "artifacts_bucket_name" {
  description = "Bucket holding the releases and the host's files; null for the account's artifacts replica in the recovery region (bootstrap's artifacts_replica_bucket_name)."
  type        = string
  default     = null
}

variable "artifacts_region" {
  description = "Region of the artifacts bucket; null for the recovery region, where the replica lives."
  type        = string
  default     = null
}

variable "temporal" {
  description = "Temporal namespace and address the services use; null leaves them out of the services' environment."
  type = object({
    namespace = string
    address   = string
  })
  default = null
}

variable "sentry_dsns" {
  description = "Public DSN of the api and worker Sentry projects; empty leaves them out."
  type        = map(string)
  default     = {}
}

variable "grafana_otlp_endpoint" {
  description = "OTLP endpoint of the Grafana Cloud stack the Collector exports to."
  type        = string
}

variable "grafana_instance_id" {
  description = "Instance id of the Grafana Cloud stack."
  type        = string
}

variable "grafana_url" {
  description = "URL of the Grafana Cloud stack, whose alert rules the host's API canary reads."
  type        = string
}
