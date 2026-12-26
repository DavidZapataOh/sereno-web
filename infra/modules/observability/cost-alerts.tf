# The cost rule group. Infrastructure cost per component comes from Cost Explorer and the AWS budgets, never
# from CloudWatch metrics here, which bill per query.
locals {
  # Grafana Cloud Free's monthly allowances (https://grafana.com/pricing/). The usage data source has live
  # active series, which the bill takes the p95 of, and the per-second ingest rates of logs and traces, which
  # become a month at the last day's pace. Synthetic executions have no usage metric there; they are fixed by
  # the checks (two probes every 2 minutes: prod all month and staging within its 40 hours, about 46 % of the
  # 100k), which the synthetic module bounds.
  free_quotas = {
    "metrics-series" = { usage = "sum(grafanacloud_instance_active_series)", metric = "grafanacloud_instance_active_series", included = 10000 }
    "logs-gb"        = { usage = "sum(avg_over_time(grafanacloud_logs_instance_billable_bytes_received_per_second[1d])) * 2592000 / 1e9", metric = "grafanacloud_logs_instance_billable_bytes_received_per_second", included = 50 }
    "traces-gb"      = { usage = "sum(avg_over_time(grafanacloud_traces_instance_bytes_received_per_second[1d])) * 2592000 / 1e9", metric = "grafanacloud_traces_instance_bytes_received_per_second", included = 50 }
  }

  # One series per quota, labeled quota, with the share used. A usage metric that goes missing would silently
  # drop its quota, so its absence is a series of its own, <quota>-missing, at 1: above the threshold.
  free_quota_usage = join(" or ", flatten([
    for name, q in local.free_quotas : [
      "label_replace((${q.usage}) / ${q.included}, \"quota\", \"${name}\", \"\", \"\")",
      "label_replace(absent(${q.metric}), \"quota\", \"${name}-missing\", \"\", \"\")",
    ]
  ]))

  all_cost_rules = {
    "cost-guard-hard-block" = {
      summary        = "A daily budget stopped essential paid work ({{ $labels.kind }})."
      expr           = "sum by (kind) (increase(cost_guard_blocked_total{${local.env_filter},limit=\"hard\"}[15m]))"
      evaluator      = "gt"
      threshold      = 0
      pending_period = "0s"
      severity       = "notify"
    }
    # The guard fails closed when its counters are unreachable, so every paid call is refused.
    "cost-guard-unavailable" = {
      summary        = "The cost guard cannot reach its counters and refuses paid work ({{ $labels.kind }})."
      expr           = "sum by (kind) (increase(cost_guard_blocked_total{${local.env_filter},limit=\"unavailable\"}[5m]))"
      evaluator      = "gt"
      threshold      = 0
      pending_period = "0s"
      severity       = "page"
    }
    "ai-spend-daily" = {
      summary        = "AI spend over the last 24 hours is above USD ${var.ai_daily_spend_alert_usd}."
      expr           = "sum(increase(ai_cost_usd_total{${local.env_filter}}[24h]))"
      evaluator      = "gt"
      threshold      = var.ai_daily_spend_alert_usd
      pending_period = "0s"
      severity       = "notify"
    }
    # The quota belongs to the stack both environments share: one environment watches it, even while dormant.
    # Crossing 80 % is the signal to move to Grafana Pro; an hour's pending period lets a short spike of active
    # series pass.
    "free-quota-80" = {
      summary          = "Grafana Cloud Free's {{ $labels.quota }} quota is more than 80 % used, or its usage metric is missing."
      expr             = local.free_quota_usage
      evaluator        = "gt"
      threshold        = 0.8
      pending_period   = "1h"
      severity         = "notify"
      datasource_uid   = var.usage_datasource_uid
      environment_only = false
    }
  }

  cost_rules = { for name, rule in local.all_cost_rules : name => rule if var.stack_alerts || name != "free-quota-80" }
}
