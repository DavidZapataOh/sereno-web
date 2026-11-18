variable "grafana_url" {
  description = "URL of the Grafana Cloud stack that serves every environment."
  type        = string
}

variable "datasource_uid" {
  description = "UID of the stack's Prometheus (Mimir) data source."
  type        = string
  default     = "grafanacloud-prom"
}

variable "prod_enabled" {
  description = "Whether prod runs. Null (the default) reads enabled from envs/prod/terraform.tfvars, so the two roots cannot disagree."
  type        = bool
  default     = null
}
