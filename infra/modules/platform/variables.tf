variable "env" {
  description = "Stack: prod or staging. Names, sizes and protections follow it."
  type        = string

  validation {
    condition     = contains(["prod", "staging"], var.env)
    error_message = "env must be prod or staging."
  }
}

variable "enabled" {
  description = "Create the stack's infrastructure. Prod stays false until real users need it; Sentry projects and the preview API origin do not depend on it."
  type        = bool
}

variable "cidr" {
  description = "VPC CIDR block: 10.30.0.0/16 in prod, 10.20.0.0/16 in staging."
  type        = string
}

variable "break_glass_role_arn" {
  description = "Only role allowed to disable or schedule deletion of a prod KMS key. Required in prod."
  type        = string
  default     = null

  validation {
    condition     = var.env != "prod" || var.break_glass_role_arn != null
    error_message = "break_glass_role_arn is required in prod."
  }
}

variable "cloudflare_zone_id" {
  description = "Cloudflare zone id of sereno.finance."
  type        = string
}

variable "vercel_team_id" {
  description = "Vercel team of the web project. Required in prod, which owns the project's API_ORIGIN."
  type        = string
  default     = null

  validation {
    condition     = var.env != "prod" || var.vercel_team_id != null
    error_message = "vercel_team_id is required in prod."
  }
}

variable "vercel_project_id" {
  description = "Vercel project of the web. Required in prod, which owns the project's API_ORIGIN."
  type        = string
  default     = null

  validation {
    condition     = var.env != "prod" || var.vercel_project_id != null
    error_message = "vercel_project_id is required in prod."
  }
}

variable "sentry_organization" {
  description = "Slug of the Sentry organization. Required in prod, which owns the projects every stack reports to."
  type        = string
  default     = null

  validation {
    condition     = var.env != "prod" || var.sentry_organization != null
    error_message = "sentry_organization is required in prod."
  }
}

variable "sentry_team" {
  description = "Slug of the Sentry team that owns the projects. Required in prod."
  type        = string
  default     = null

  validation {
    condition     = var.env != "prod" || var.sentry_team != null
    error_message = "sentry_team is required in prod."
  }
}

variable "sentry_dsns" {
  description = "Public DSN of each Sentry project (api, worker, web), from the prod stack's sentry_dsns output. Staging only: prod reads them from its own projects."
  type        = map(string)
  default     = null

  validation {
    condition     = var.env == "staging" ? try(sort(keys(var.sentry_dsns)) == tolist(["api", "web", "worker"]), false) : var.sentry_dsns == null
    error_message = "Staging needs the api, worker and web DSNs; prod takes none."
  }
}

variable "temporal" {
  description = "Namespace of a stack whose namespace outlives it (staging, created by infra/envs/staging-temporal). Null in prod, where this module creates it."
  type = object({
    namespace          = string
    address            = string
    service_account_id = string
  })
  default = null

  validation {
    condition     = (var.env == "staging") == (var.temporal != null)
    error_message = "Staging needs its persistent namespace; prod creates its own."
  }
}

variable "grafana_otlp_endpoint" {
  description = "OTLP endpoint of the Grafana Cloud stack every environment exports to; not a secret."
  type        = string
}

variable "grafana_instance_id" {
  description = "Instance id of the Grafana Cloud stack; not a secret."
  type        = string
}

variable "grafana_url" {
  description = "URL of the Grafana Cloud stack, whose alert rules the host's API canary reads; not a secret."
  type        = string
}

variable "rotation_lambda_zip" {
  description = "Path to the secret-rotation bootstrap.zip built by infra/scripts/build-lambda.sh."
  type        = string
}

variable "artifacts_bucket_name" {
  description = "Persistent artifacts bucket of the account (bootstrap output artifacts_bucket_name)."
  type        = string
}

variable "temporal_rotator_secret_arn" {
  description = "Secret of the rotation function's Namespace Admin key (bootstrap output temporal_rotator_secret_arn)."
  type        = string
}

variable "alert_email" {
  description = "Address that receives the stack's CloudWatch alarms; the subscription is confirmed from the first email."
  type        = string
  default     = "accounts@sereno.finance"
}

variable "replicate" {
  description = "Staging only: replicate keys, documents, backups and secrets to the recovery region for a regional recovery drill. Prod always does."
  type        = bool
  default     = false

  validation {
    condition     = !var.replicate || var.env == "staging"
    error_message = "Only staging chooses; prod always replicates."
  }
}
