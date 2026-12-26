# https://grafana.com/docs/grafana-cloud/testing/synthetic-monitoring/
# Two probes every 2 minutes: 2 x 30 x 24 x 31 = 44,640 executions a month for an environment that is always
# on, 45 % of the free 100,000; staging only runs during its sessions (40 hours a month at most, 2,400).
# It probes /readyz, so a running API that cannot reach its database counts as down; api-down shares the job name.
resource "grafana_synthetic_monitoring_check" "api_readyz" {
  count = local.alerting ? 1 : 0

  job                = "api-readyz"
  target             = local.probe_target
  enabled            = var.mode == "live"
  probes             = var.probe_ids
  frequency          = 120000
  basic_metrics_only = true

  labels = {
    sereno_env = var.env
  }

  settings {
    http {
      method             = "GET"
      fail_if_not_ssl    = true
      valid_status_codes = [200]
    }
  }

  # staging's check is switched on and off by the staging workflow as sessions start and end.
  lifecycle {
    ignore_changes = [enabled]
  }
}
