mock_provider "grafana" {
  override_during = plan

  # The API assigns SLO UUIDs; the SLO dashboard lists them.
  mock_resource "grafana_slo" {
    defaults = {
      id = "mock-slo-uuid"
    }
  }
}

# The stack's data sources, by the names Grafana Cloud gives them.
override_data {
  target          = data.grafana_data_source.prometheus
  override_during = plan
  values = {
    name = "grafanacloud-example-prom"
  }
}

override_data {
  target          = data.grafana_data_source.usage
  override_during = plan
  values = {
    name = "grafanacloud-example-usage"
  }
}

variables {
  env                      = "prod"
  mode                     = "live"
  api_domain               = "api.sereno.finance"
  datasource_uid           = "grafanacloud-prom"
  usage_datasource_uid     = "grafanacloud-usage"
  probe_ids                = [11, 22]
  stack_alerts             = true
  ai_daily_spend_alert_usd = 17
}

run "six_slos_with_launch_objectives" {
  command = plan

  assert {
    condition     = length(grafana_slo.this) == 6
    error_message = "Six SLOs."
  }

  assert {
    condition = {
      for k, s in grafana_slo.this : k => [s.objectives[0].value, s.objectives[0].window]
      } == {
      "api-availability"        = [0.995, "28d"]
      "web-availability"        = [0.999, "28d"]
      "first-number-latency"    = [0.95, "7d"]
      "whatsapp-reply-latency"  = [0.95, "7d"]
      "statements-reconciled"   = [0.995, "28d"]
      "deadline-alert-delivery" = [0.999, "28d"]
    }
    error_message = "Each SLO has its launch objective and window."
  }

  assert {
    condition = alltrue([
      for s in grafana_slo.this :
      s.query[0].type == "freeform"
      && strcontains(s.query[0].freeform[0].query, "deployment_environment_name=\"prod\"")
      && !strcontains(s.query[0].freeform[0].query, "staging")
      && s.destination_datasource[0].uid == "grafanacloud-prom"
      && s.folder_uid == "sereno-prod"
      && contains([for l in s.label : "${l.key}=${l.value}"], "sereno_env=prod")
    ])
    error_message = "Every SLO reads only its environment, writes to the stack's Prometheus and lives in the environment's folder."
  }

  assert {
    condition = (
      grafana_slo.this["api-availability"].query[0].freeform[0].query
      == "sum(rate(caddy_http_request_duration_seconds_count_total{deployment_environment_name=\"prod\",host=\"api.sereno.finance\",code!~\"5..\"}[$__rate_interval])) / sum(rate(caddy_http_request_duration_seconds_count_total{deployment_environment_name=\"prod\",host=\"api.sereno.finance\"}[$__rate_interval]))"
    )
    error_message = "API availability counts Caddy's non-5xx answers on the API host only."
  }

  assert {
    condition = (
      grafana_slo.this["web-availability"].query[0].freeform[0].query
      == "sum(rate(traces_span_metrics_calls_total{deployment_environment_name=\"prod\",service_name=\"web\",span_kind=\"SPAN_KIND_SERVER\",sereno_status_class!=\"5xx\"}[$__rate_interval])) / sum(rate(traces_span_metrics_calls_total{deployment_environment_name=\"prod\",service_name=\"web\",span_kind=\"SPAN_KIND_SERVER\"}[$__rate_interval]))"
    )
    error_message = "Web availability reads the span metrics' status class, not the status code."
  }

  assert {
    condition = (
      grafana_slo.this["whatsapp-reply-latency"].query[0].freeform[0].query
      == "((sum(rate(whatsapp_reply_latency_seconds_bucket{deployment_environment_name=\"prod\",path=\"deterministic\",le=\"5\"}[$__rate_interval])) or vector(0)) + (sum(rate(whatsapp_reply_latency_seconds_bucket{deployment_environment_name=\"prod\",path=\"llm\",le=\"12\"}[$__rate_interval])) or vector(0))) / sum(rate(whatsapp_reply_latency_seconds_count{deployment_environment_name=\"prod\"}[$__rate_interval]))"
    )
    error_message = "WhatsApp replies count as good under 5 s (deterministic) or 12 s (LLM), even when one path has no traffic."
  }

  assert {
    condition = (
      grafana_slo.this["first-number-latency"].query[0].freeform[0].query
      == "sum(rate(first_number_latency_seconds_bucket{deployment_environment_name=\"prod\",le=\"600\"}[$__rate_interval])) / sum(rate(first_number_latency_seconds_count{deployment_environment_name=\"prod\"}[$__rate_interval]))"
      && grafana_slo.this["statements-reconciled"].query[0].freeform[0].query
      == "sum(rate(statements_reconciled_total{deployment_environment_name=\"prod\"}[$__rate_interval])) / sum(rate(statements_supported_total{deployment_environment_name=\"prod\"}[$__rate_interval]))"
      && grafana_slo.this["deadline-alert-delivery"].query[0].freeform[0].query
      == "sum(rate(deadline_alert_delivered_before_due_total{deployment_environment_name=\"prod\"}[$__rate_interval])) / sum(rate(deadline_alert_due_total{deployment_environment_name=\"prod\"}[$__rate_interval]))"
    )
    error_message = "First number within 10 minutes, reconciled statements and on-time deadline alerts."
  }

  assert {
    condition = alltrue([
      for k, s in grafana_slo.this :
      length(s.alerting) == 1
      && [for l in s.alerting[0].label : "${l.key}=${l.value}"] == ["sereno_env=prod"]
      && [for l in s.alerting[0].fastburn[0].label : "${l.key}=${l.value}"] == concat(["severity=page"], k == "web-availability" ? ["rollback=web"] : [])
      && [for l in s.alerting[0].slowburn[0].label : "${l.key}=${l.value}"] == ["severity=notify"]
    ])
    error_message = "Fast burn pages, slow burn notifies, and only the web's fast burn in prod rolls the web back."
  }

  assert {
    condition     = toset([for r in grafana_rule_group.this["slo-extra"].rule : r.name]) == toset(["unverified-figures", "api-down", "worker-activity-failure-rate", "official-rate-missing", "first-number-p50"])
    error_message = "slo-extra holds the five contract rules."
  }

  assert {
    condition = {
      for r in grafana_rule_group.this["slo-extra"].rule : r.name => [r.labels, r.for, r.is_paused, r.no_data_state]
      } == {
      "unverified-figures"           = [tomap({ severity = "page", sereno_env = "prod" }), "0s", false, "OK"]
      "api-down"                     = [tomap({ severity = "page", sereno_env = "prod" }), "2m", false, "OK"]
      "worker-activity-failure-rate" = [tomap({ severity = "notify", sereno_env = "prod" }), "0s", false, "OK"]
      "official-rate-missing"        = [tomap({ severity = "notify", sereno_env = "prod" }), "10m", false, "OK"]
      "first-number-p50"             = [tomap({ severity = "notify", sereno_env = "prod" }), "15m", false, "OK"]
    }
    error_message = "Each rule has its severity, pending period and environment, and silence is not an alert."
  }

  assert {
    condition = {
      for r in grafana_rule_group.this["slo-extra"].rule : r.name => jsondecode(r.data[0].model).expr
      } == {
      "unverified-figures"           = "sum(increase(unverified_figure_sent_total{deployment_environment_name=\"prod\"}[5m]))"
      "api-down"                     = "max(probe_success{job=\"api-readyz\",instance=\"https://api.sereno.finance/readyz\"})"
      "worker-activity-failure-rate" = "sum by (service_version) (rate(temporal_activity_execution_failed_total{deployment_environment_name=\"prod\",job=\"worker\"}[10m])) / sum by (service_version) (rate(temporal_activity_execution_latency_seconds_count{deployment_environment_name=\"prod\",job=\"worker\"}[10m]))"
      "official-rate-missing"        = "(max(last_over_time(official_rate_ends_seconds{deployment_environment_name=\"prod\"}[10d])) or vector(0)) - time()"
      "first-number-p50"             = "histogram_quantile(0.5, sum by (le) (rate(first_number_latency_seconds_bucket{deployment_environment_name=\"prod\"}[1h])))"
    }
    error_message = "Each rule queries its own environment's signal."
  }

  assert {
    condition = {
      for r in grafana_rule_group.this["slo-extra"].rule : r.name => [
        jsondecode(r.data[1].model).conditions[0].evaluator.type,
        jsondecode(r.data[1].model).conditions[0].evaluator.params[0],
      ]
      } == {
      "unverified-figures"           = ["gt", 0]
      "api-down"                     = ["lt", 1]
      "worker-activity-failure-rate" = ["gt", 0.05]
      "official-rate-missing"        = ["lt", 10800]
      "first-number-p50"             = ["gt", 180]
    }
    error_message = "Zero unverified figures, both probes failing, more than 5 % failed activities, a rate missing 3 hours ahead, a median above 3 minutes."
  }

  assert {
    condition     = grafana_rule_group.this["slo-extra"].name == "slo-extra" && grafana_rule_group.this["slo-extra"].folder_uid == "sereno-prod" && grafana_folder.this.uid == "sereno-prod"
    error_message = "The rules live in the environment's folder."
  }
}

run "synthetic_probe_within_free_quota" {
  command = plan

  assert {
    condition = (
      grafana_synthetic_monitoring_check.api_readyz[0].frequency == 120000
      && grafana_synthetic_monitoring_check.api_readyz[0].probes == toset([11, 22])
      && grafana_synthetic_monitoring_check.api_readyz[0].job == "api-readyz"
      && grafana_synthetic_monitoring_check.api_readyz[0].target == "https://api.sereno.finance/readyz"
      && grafana_synthetic_monitoring_check.api_readyz[0].enabled == true
      && one(one(grafana_synthetic_monitoring_check.api_readyz[0].settings).http).method == "GET"
    )
    error_message = "A live environment probes GET /readyz every 2 minutes from two probes."
  }
}

run "probes_need_two_locations" {
  command = plan

  variables {
    probe_ids = [11]
  }

  expect_failures = [var.probe_ids]
}

run "staging_check_waits_for_sessions" {
  command = plan

  variables {
    env        = "staging"
    mode       = "session"
    api_domain = "api.staging.sereno.finance"
  }

  assert {
    condition = (
      grafana_synthetic_monitoring_check.api_readyz[0].enabled == false
      && grafana_synthetic_monitoring_check.api_readyz[0].target == "https://api.staging.sereno.finance/readyz"
    )
    error_message = "Staging's check exists disabled; the staging workflow switches it on and off."
  }

  assert {
    condition = alltrue([
      for k, s in grafana_slo.this :
      [for l in s.alerting[0].fastburn[0].label : "${l.key}=${l.value}"] == ["severity=page"]
      && [for l in s.alerting[0].label : "${l.key}=${l.value}"] == ["sereno_env=staging"]
    ])
    error_message = "Staging never asks for a web rollback, and every alert carries sereno_env=staging."
  }

  assert {
    condition     = alltrue([for r in grafana_rule_group.this["slo-extra"].rule : r.labels.sereno_env == "staging" && !r.is_paused])
    error_message = "Staging's rules run and carry their environment."
  }

  assert {
    condition = one([
      for r in grafana_rule_group.this["slo-extra"].rule : jsondecode(r.data[0].model).expr if r.name == "official-rate-missing"
    ]) == "max(official_rate_ends_seconds{deployment_environment_name=\"staging\"}) - time()"
    error_message = "Between sessions the worker is down, and its silence is not a missing rate."
  }

  assert {
    condition = alltrue(concat(
      [for s in grafana_slo.this : strcontains(s.query[0].freeform[0].query, "deployment_environment_name=\"staging\"") && !strcontains(s.query[0].freeform[0].query, "prod")],
      [for r in grafana_rule_group.this["slo-extra"].rule : strcontains(r.data[0].model, "staging") && !strcontains(r.data[0].model, "prod")],
    ))
    error_message = "Staging's SLOs and rules read only staging's signals."
  }
}

run "dormant_environment_measures_without_alerting" {
  command = plan

  variables {
    mode = "dormant"
  }

  assert {
    condition     = length(grafana_synthetic_monitoring_check.api_readyz) == 0
    error_message = "A disabled environment has no probe: it would page forever for a host that does not exist."
  }

  assert {
    condition     = length(grafana_slo.this) == 6 && alltrue([for s in grafana_slo.this : length(s.alerting) == 0])
    error_message = "A disabled environment keeps its SLOs but generates no alert rules."
  }

  assert {
    condition = (
      toset([for r in grafana_rule_group.this["slo-extra"].rule : r.name]) == toset(["unverified-figures", "worker-activity-failure-rate", "official-rate-missing", "first-number-p50"])
      && alltrue([for r in grafana_rule_group.this["slo-extra"].rule : r.is_paused])
    )
    error_message = "A disabled environment has no api-down rule, and its other rules are paused."
  }
}

run "dashboards_per_environment" {
  command = plan

  assert {
    condition     = length(grafana_dashboard.this) == 4
    error_message = "Four dashboards per environment."
  }

  assert {
    condition     = sort([for d in grafana_dashboard.this : jsondecode(d.config_json).title]) == tolist(["Cost", "Ledger", "Operations", "SLO"])
    error_message = "Operations, SLO, Cost and Ledger."
  }

  assert {
    condition = (
      { for k, d in grafana_dashboard.this : k => jsondecode(d.config_json).uid } == {
        operations = "sereno-prod-operations"
        slo        = "sereno-prod-slo"
        cost       = "sereno-prod-cost"
        ledger     = "sereno-prod-ledger"
      }
      && alltrue([for d in grafana_dashboard.this : !contains(keys(jsondecode(d.config_json)), "id") && d.folder == "sereno-prod"])
    )
    error_message = "Each dashboard has a fixed uid of its environment, no id, and lives in the environment's folder."
  }

  assert {
    condition = alltrue(flatten([
      for d in grafana_dashboard.this : [
        for v in jsondecode(d.config_json).templating.list : (
          v.name == "env" ? v.type == "constant" && v.query == "prod" && v.hide == 2 :
          v.name == "datasource" ? v.type == "datasource" && v.current.value == "grafanacloud-prom" && v.regex == "/^grafanacloud-example-prom$/" && v.hide == 2 :
          v.name == "usage" ? v.type == "datasource" && v.current.value == "grafanacloud-usage" && v.regex == "/^grafanacloud-example-usage$/" && v.hide == 2 :
          v.name == "probe_target" ? v.type == "constant" && v.query == "https://api.sereno.finance/readyz" :
          v.name == "slo"
        )
      ]
    ]))
    error_message = "The environment fixes the hidden env, data source and probe variables of every dashboard."
  }

  assert {
    condition = alltrue(flatten([
      for d in grafana_dashboard.this : [
        for p in jsondecode(d.config_json).panels : contains(["$${datasource}", "$${usage}"], p.datasource.uid) if p.type != "row" && p.type != "text"
      ]
    ]))
    error_message = "Panels read the data sources through the variables, never a literal UID."
  }

  assert {
    condition = (
      [for v in jsondecode(grafana_dashboard.this["slo"].config_json).templating.list : v.query if v.name == "slo"]
      == [join(",", [for k in sort(keys(grafana_slo.this)) : "${k} : ${grafana_slo.this[k].id}"])]
    )
    error_message = "The SLO dashboard lists the environment's six SLOs by name and reads their recordings by UUID."
  }

  # The metric names each dashboard reads: those the services, the Collector, Temporal and Grafana export.
  assert {
    condition = {
      for k, d in grafana_dashboard.this : k => toset(flatten([
        for p in jsondecode(d.config_json).panels : [
          for t in try(p.targets, []) : flatten(regexall("([a-z_][a-z0-9_]*)\\{", t.expr))
        ]
      ]))
      } == {
      operations = toset([
        "traces_span_metrics_calls_total", "traces_span_metrics_duration_seconds_bucket",
        "caddy_http_request_duration_seconds_count_total",
        "system_memory_utilization_ratio", "system_cpu_utilization_ratio", "system_filesystem_utilization_ratio",
        "temporal_cloud_v1_approximate_backlog_age", "temporal_cloud_v1_activity_fail_count", "temporal_cloud_v1_activity_timeout_count",
        "temporal_activity_schedule_to_start_latency_seconds_bucket", "temporal_activity_execution_failed_total", "temporal_activity_execution_latency_seconds_count",
      ])
      slo = toset([
        "grafana_slo_sli_window", "grafana_slo_objective", "unverified_figure_sent_total", "first_number_latency_seconds_bucket", "probe_success",
      ])
      cost = toset([
        "ai_cost_usd_total", "whatsapp_messages_total", "cost_guard_blocked_total", "cost_guard_override_total",
      ])
      ledger = toset([
        "ledger_post_latency_seconds_bucket", "ledger_post_latency_seconds_count", "ledger_batch_size_bucket", "ledger_invariant_failed_total",
      ])
    }
    error_message = "Each dashboard reads exactly the metrics its signals export."
  }

  assert {
    condition = alltrue(flatten([
      for d in grafana_dashboard.this : [
        for p in jsondecode(d.config_json).panels : [
          for t in try(p.targets, []) : strcontains(t.expr, "deployment_environment_name=\"$env\"") if strcontains(t.expr, "deployment_environment_name")
        ]
      ]
    ])) && alltrue([for k in ["operations", "slo", "cost", "ledger"] : !strcontains(file("${path.module}/dashboards/${k}.json"), "prod") && !strcontains(file("${path.module}/dashboards/${k}.json"), "staging")])
    error_message = "Dashboards filter by the env variable and name no environment themselves."
  }

  assert {
    condition = (
      [for p in jsondecode(grafana_dashboard.this["cost"].config_json).panels : p.targets[0].expr if p.title == "Free quota used (whole stack)"]
      == [for r in grafana_rule_group.this["cost"].rule : jsondecode(r.data[0].model).expr if r.name == "free-quota-80"]
    )
    error_message = "The Cost dashboard shows the same quota usage free-quota-80 alerts on."
  }

  assert {
    condition = (
      [for p in jsondecode(grafana_dashboard.this["operations"].config_json).panels : [p.targets[0].expr, p.fieldConfig.defaults.max, [for s in p.fieldConfig.defaults.thresholds.steps : s.value]] if p.title == "Host memory used"]
      == [["max(system_memory_utilization_ratio{deployment_environment_name=\"$env\",state=\"used\"})", 1, [null, 0.75, 0.84]]]
    )
    error_message = "Host memory is read against the parent's budget: warning at 75 %, red at 84 % (about 3 GiB of its 3.58 GiB)."
  }

  assert {
    condition = (
      [for p in jsondecode(grafana_dashboard.this["operations"].config_json).panels : [for t in p.targets : t.expr] if p.title == "Oldest task waiting, by task queue and type"]
      == [["max by (temporal_task_queue, task_type) (temporal_cloud_v1_approximate_backlog_age{temporal_namespace=~\"sereno-$env[.].+\"})"]]
    )
    error_message = "The backlog age separates activity tasks from workflow tasks, per Temporal Cloud's task_type label."
  }
}

run "cost_alerts" {
  command = plan

  assert {
    condition     = grafana_rule_group.this["cost"].name == "cost" && grafana_rule_group.this["cost"].folder_uid == "sereno-prod" && grafana_rule_group.this["cost"].interval_seconds == 60
    error_message = "The cost rules live in the environment's folder and run every minute."
  }

  assert {
    condition = {
      for r in grafana_rule_group.this["cost"].rule : r.name => [r.labels, r.for, r.is_paused, r.no_data_state, r.data[0].datasource_uid]
      } == {
      "cost-guard-hard-block"  = [tomap({ severity = "notify", sereno_env = "prod" }), "0s", false, "OK", "grafanacloud-prom"]
      "cost-guard-unavailable" = [tomap({ severity = "page", sereno_env = "prod" }), "0s", false, "OK", "grafanacloud-prom"]
      "ai-spend-daily"         = [tomap({ severity = "notify", sereno_env = "prod" }), "0s", false, "OK", "grafanacloud-prom"]
      "free-quota-80"          = [tomap({ severity = "notify", sereno_env = "prod" }), "1h", false, "OK", "grafanacloud-usage"]
    }
    error_message = "Counters down page; hard blocks, daily AI spend and free quota notify; the quota reads Grafana's usage data source."
  }

  assert {
    condition = {
      for r in grafana_rule_group.this["cost"].rule : r.name => jsondecode(r.data[0].model).expr
      } == {
      "cost-guard-hard-block"  = "sum by (kind) (increase(cost_guard_blocked_total{deployment_environment_name=\"prod\",limit=\"hard\"}[15m]))"
      "cost-guard-unavailable" = "sum by (kind) (increase(cost_guard_blocked_total{deployment_environment_name=\"prod\",limit=\"unavailable\"}[5m]))"
      "ai-spend-daily"         = "sum(increase(ai_cost_usd_total{deployment_environment_name=\"prod\"}[24h]))"
      "free-quota-80"          = "label_replace((sum(avg_over_time(grafanacloud_logs_instance_billable_bytes_received_per_second[1d])) * 2592000 / 1e9) / 50, \"quota\", \"logs-gb\", \"\", \"\") or label_replace(absent(grafanacloud_logs_instance_billable_bytes_received_per_second), \"quota\", \"logs-gb-missing\", \"\", \"\") or label_replace((sum(grafanacloud_instance_active_series)) / 10000, \"quota\", \"metrics-series\", \"\", \"\") or label_replace(absent(grafanacloud_instance_active_series), \"quota\", \"metrics-series-missing\", \"\", \"\") or label_replace((sum(avg_over_time(grafanacloud_traces_instance_bytes_received_per_second[1d])) * 2592000 / 1e9) / 50, \"quota\", \"traces-gb\", \"\", \"\") or label_replace(absent(grafanacloud_traces_instance_bytes_received_per_second), \"quota\", \"traces-gb-missing\", \"\", \"\")"
    }
    error_message = "Each cost rule reads its own signal; the quota compares live active series with Grafana Cloud Free's 10k and a month of logs and traces at the last day's pace with its 50 GB each, and a usage metric that goes missing alerts as <quota>-missing."
  }

  assert {
    condition = {
      for r in grafana_rule_group.this["cost"].rule : r.name => [
        jsondecode(r.data[1].model).conditions[0].evaluator.type,
        jsondecode(r.data[1].model).conditions[0].evaluator.params[0],
      ]
      } == {
      "cost-guard-hard-block"  = ["gt", 0]
      "cost-guard-unavailable" = ["gt", 0]
      "ai-spend-daily"         = ["gt", 17]
      "free-quota-80"          = ["gt", 0.8]
    }
    error_message = "Any hard block, any unavailable block, more than the daily AI threshold, any quota above 80 %."
  }
}

run "ai_threshold_must_be_positive" {
  command = plan

  variables {
    ai_daily_spend_alert_usd = 0
  }

  expect_failures = [var.ai_daily_spend_alert_usd]
}

run "staging_dashboards_and_cost_rules" {
  command = plan

  variables {
    env          = "staging"
    mode         = "session"
    api_domain   = "api.staging.sereno.finance"
    stack_alerts = false
  }

  assert {
    condition = (
      sort([for d in grafana_dashboard.this : jsondecode(d.config_json).uid]) == tolist(["sereno-staging-cost", "sereno-staging-ledger", "sereno-staging-operations", "sereno-staging-slo"])
      && alltrue([for d in grafana_dashboard.this : d.folder == "sereno-staging" && one([for v in jsondecode(d.config_json).templating.list : v.query if v.name == "env"]) == "staging"])
    )
    error_message = "Staging has its own dashboards, fixed to staging."
  }

  assert {
    condition = (
      toset([for r in grafana_rule_group.this["cost"].rule : r.name]) == toset(["cost-guard-hard-block", "cost-guard-unavailable", "ai-spend-daily"])
      && alltrue([for r in grafana_rule_group.this["cost"].rule : r.labels.sereno_env == "staging" && strcontains(r.data[0].model, "deployment_environment_name=\\\"staging\\\"")])
    )
    error_message = "The stack's quota is alerted once, from the environment that holds the stack alerts; staging's cost rules read staging."
  }
}

run "dormant_cost_rules_pause_but_quota_keeps_watch" {
  command = plan

  variables {
    mode = "dormant"
  }

  assert {
    condition = {
      for r in grafana_rule_group.this["cost"].rule : r.name => r.is_paused
      } == {
      "cost-guard-hard-block"  = true
      "cost-guard-unavailable" = true
      "ai-spend-daily"         = true
      "free-quota-80"          = false
    }
    error_message = "A dormant environment pauses its own cost rules; the quota of the shared stack is still watched."
  }
}
