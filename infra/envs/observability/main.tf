# Grafana objects of every environment, in one stack (the free plan has one). This root outlives staging's
# sessions, so SLO history survives them, and it holds no AWS resources. Tokens come from the environment,
# never from variables: GRAFANA_AUTH (service account), GRAFANA_SM_URL and GRAFANA_SM_ACCESS_TOKEN
# (Synthetic Monitoring). IRM's URL is derived from the stack.
provider "grafana" {
  url = var.grafana_url
}

locals {
  prod_enabled = coalesce(var.prod_enabled, provider::terraform::decode_tfvars(file("${path.module}/../prod/terraform.tfvars")).enabled)

  environments = {
    staging = { mode = "session", api_domain = "api.staging.sereno.finance" }
    prod    = { mode = local.prod_enabled ? "live" : "dormant", api_domain = "api.sereno.finance" }
  }
}

# The host runs in us-east-1 (North Virginia), so the probes run elsewhere: Ohio and São Paulo.
data "grafana_synthetic_monitoring_probes" "this" {}

module "observability" {
  source   = "../../modules/observability"
  for_each = local.environments

  env            = each.key
  mode           = each.value.mode
  api_domain     = each.value.api_domain
  datasource_uid = var.datasource_uid
  probe_ids = [
    data.grafana_synthetic_monitoring_probes.this.probes["Ohio"],
    data.grafana_synthetic_monitoring_probes.this.probes["SaoPaulo"],
  ]
}
