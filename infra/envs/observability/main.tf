# Grafana objects of every environment, in one stack (the free plan has one). This root outlives staging's
# sessions, so SLO history survives them, and it holds no AWS resources. Tokens come from the environment,
# never from variables: GRAFANA_AUTH (service account), GRAFANA_SM_URL and GRAFANA_SM_ACCESS_TOKEN
# (Synthetic Monitoring). IRM's URL is derived from the stack.
provider "grafana" {
  url = var.grafana_url
}

locals {
  prod_enabled = provider::terraform::decode_tfvars(file(coalesce(var.prod_tfvars, "${path.module}/../prod/terraform.tfvars"))).enabled

  # AI alert thresholds: prod's is the cost model's upper bound for AI, USD 0.50 per user a month, at 1,000 users
  # (about USD 17 a day); staging runs only test traffic. prod alone watches the free quota of the shared stack,
  # so it is alerted once.
  environments = {
    staging = {
      mode                     = "session"
      api_domain               = "api.staging.sereno.finance"
      ai_daily_spend_alert_usd = 1
      stack_alerts             = false
    }
    prod = {
      mode                     = local.prod_enabled ? "live" : "dormant"
      api_domain               = "api.sereno.finance"
      ai_daily_spend_alert_usd = 17
      stack_alerts             = true
    }
  }
}

# The host runs in us-east-1 (North Virginia), so the probes run elsewhere: Ohio and São Paulo.
data "grafana_synthetic_monitoring_probes" "this" {}

module "observability" {
  source   = "../../modules/observability"
  for_each = local.environments

  env                      = each.key
  mode                     = each.value.mode
  api_domain               = each.value.api_domain
  datasource_uid           = var.datasource_uid
  usage_datasource_uid     = var.usage_datasource_uid
  ai_daily_spend_alert_usd = each.value.ai_daily_spend_alert_usd
  stack_alerts             = each.value.stack_alerts
  probe_ids = [
    data.grafana_synthetic_monitoring_probes.this.probes["Ohio"],
    data.grafana_synthetic_monitoring_probes.this.probes["SaoPaulo"],
  ]
}
