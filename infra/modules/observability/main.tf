# One Grafana Cloud stack serves both environments (the free plan has one), so everything here is scoped to
# var.env: queries filter deployment_environment_name, alerts carry sereno_env, and the objects live in the
# environment's folder. Names stay the contract names; the folder and the label tell environments apart.
locals {
  env_filter = "deployment_environment_name=\"${var.env}\""
  alerting   = var.mode != "dormant"
}

resource "grafana_folder" "this" {
  uid   = "sereno-${var.env}"
  title = "Sereno ${var.env}"
}
