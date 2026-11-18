variable "grafana_url" {
  description = "URL of the Grafana Cloud stack that serves every environment."
  type        = string
}

variable "datasource_uid" {
  description = "UID of the stack's Prometheus (Mimir) data source."
  type        = string
  default     = "grafanacloud-prom"
}

variable "prod_tfvars" {
  description = "tfvars file whose enabled flag says whether prod runs. Null (the default) reads envs/prod/terraform.tfvars, so the two roots cannot disagree."
  type        = string
  default     = null
}
