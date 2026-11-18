variable "env" {
  description = "Environment the SLOs and rules measure: the deployment.environment.name every signal carries."
  type        = string

  validation {
    condition     = contains(["staging", "prod"], var.env)
    error_message = "env is staging or prod."
  }
}

variable "mode" {
  description = <<-EOT
    How the environment runs. live: always on, probed and alerting. session: up only during sessions; the
    probe is created disabled and the staging workflow switches it, rules and SLO alerts stay on (silence is
    not an alert). dormant: not running; SLOs exist without alert rules, slo-extra is paused, no probe.
  EOT
  type        = string

  validation {
    condition     = contains(["live", "session", "dormant"], var.mode)
    error_message = "mode is live, session or dormant."
  }
}

variable "api_domain" {
  description = "Host name of the environment's API, as Caddy labels its requests (host) and the probe reaches it."
  type        = string
}

variable "datasource_uid" {
  description = "UID of the stack's Prometheus (Mimir) data source, which the SLOs and rules read and write."
  type        = string
}

variable "probe_ids" {
  description = "Synthetic Monitoring probes that check the API: one in the United States and one in South America."
  type        = list(number)

  validation {
    condition     = length(var.probe_ids) == 2
    error_message = "Two probes: api-down fires only when both fail."
  }
}

variable "usage_datasource_uid" {
  description = "UID of the stack's grafanacloud-usage data source, where Grafana Cloud reports the organization's usage."
  type        = string
}

variable "stack_alerts" {
  description = "Whether this environment's folder also holds the alerts about the stack both environments share (free-quota-80). Exactly one environment sets it."
  type        = bool
}

variable "ai_daily_spend_alert_usd" {
  description = "AI spend of the environment over 24 hours, in US dollars, above which ai-spend-daily notifies."
  type        = number

  validation {
    condition     = var.ai_daily_spend_alert_usd > 0
    error_message = "ai_daily_spend_alert_usd is a positive amount."
  }
}
