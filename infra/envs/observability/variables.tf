variable "grafana_url" {
  description = "URL of the Grafana Cloud stack that serves every environment."
  type        = string
}

variable "datasource_uid" {
  description = "UID of the stack's Prometheus (Mimir) data source."
  type        = string
  default     = "grafanacloud-prom"
}

variable "usage_datasource_uid" {
  description = "UID of the stack's grafanacloud-usage data source, which reports the organization's Grafana Cloud usage."
  type        = string
  default     = "grafanacloud-usage"
}

variable "prod_tfvars" {
  description = "tfvars file whose enabled flag says whether prod runs. Null (the default) reads envs/prod/terraform.tfvars, so the two roots cannot disagree."
  type        = string
  default     = null
}
