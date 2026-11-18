# Rules outside the SLOs. Each evaluates an instant PromQL query (A) against a threshold (B). Missing data is
# OK: staging is down between sessions and a dormant environment sends nothing.
locals {
  probe_target = "https://${var.api_domain}/healthz"

  extra_rules = {
    # Zero tolerance: an unverified figure has no error budget, so it is a rule and not an SLO.
    "unverified-figures" = {
      summary   = "A figure without a verified source reached a user."
      expr      = "sum(increase(unverified_figure_sent_total{${local.env_filter}}[5m]))"
      evaluator = "gt"
      threshold = 0
      for       = "0s"
      severity  = "page"
    }
    # Caddy cannot count requests when the host is down, so the probes cover it: both failing for 4 minutes.
    # Synthetic Monitoring's metrics carry no deployment_environment_name; the probed URL (instance) is what
    # tells the environments apart.
    "api-down" = {
      summary   = "The API does not answer either probe."
      expr      = "max(probe_success{job=\"api-readyz\",instance=\"${local.probe_target}\"})"
      evaluator = "lt"
      threshold = 1
      for       = "4m"
      severity  = "page"
    }
    # Temporal Cloud's activity metrics carry no build id, so the worker's own SDK metrics are read, by the
    # service.version Grafana Cloud promotes to service_version (the worker sets it to its build id).
    "worker-activity-failure-rate" = {
      summary   = "More than 5 % of a worker build's activities failed in 10 minutes."
      expr      = "sum by (service_version) (rate(temporal_activity_execution_failed_total{${local.env_filter},job=\"worker\"}[10m])) / sum by (service_version) (rate(temporal_activity_execution_latency_seconds_count{${local.env_filter},job=\"worker\"}[10m]))"
      evaluator = "gt"
      threshold = 0.05
      for       = "0s"
      severity  = "notify"
    }
    "first-number-p50" = {
      summary   = "The median first number took more than 3 minutes over the last hour."
      expr      = "histogram_quantile(0.5, sum by (le) (rate(first_number_latency_seconds_bucket{${local.env_filter}}[1h])))"
      evaluator = "gt"
      threshold = 180
      for       = "15m"
      severity  = "notify"
    }
  }

  # A dormant environment has no probe, so api-down would only ever see silence.
  rules = { for name, rule in local.extra_rules : name => rule if local.alerting || name != "api-down" }
}

resource "grafana_rule_group" "slo_extra" {
  name             = "slo-extra"
  folder_uid       = grafana_folder.this.uid
  interval_seconds = 60

  dynamic "rule" {
    for_each = local.rules

    content {
      name           = rule.key
      condition      = "B"
      for            = rule.value.for
      no_data_state  = "OK"
      exec_err_state = "Error"
      is_paused      = !local.alerting

      labels = {
        severity   = rule.value.severity
        sereno_env = var.env
      }

      annotations = {
        summary = rule.value.summary
      }

      data {
        ref_id         = "A"
        datasource_uid = var.datasource_uid

        relative_time_range {
          from = 600
          to   = 0
        }

        model = jsonencode({
          refId   = "A"
          expr    = rule.value.expr
          instant = true
          range   = false
        })
      }

      data {
        ref_id         = "B"
        datasource_uid = "__expr__"

        relative_time_range {
          from = 0
          to   = 0
        }

        model = jsonencode({
          refId      = "B"
          type       = "threshold"
          expression = "A"
          conditions = [{ evaluator = { type = rule.value.evaluator, params = [rule.value.threshold] } }]
        })
      }
    }
  }
}
