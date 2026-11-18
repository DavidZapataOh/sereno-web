mock_provider "grafana" {
  override_during = plan
}

variables {
  env            = "prod"
  mode           = "live"
  api_domain     = "api.sereno.finance"
  datasource_uid = "grafanacloud-prom"
  probe_ids      = [11, 22]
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
    condition     = toset([for r in grafana_rule_group.slo_extra.rule : r.name]) == toset(["unverified-figures", "api-down", "worker-activity-failure-rate", "first-number-p50"])
    error_message = "slo-extra holds the four contract rules."
  }

  assert {
    condition = {
      for r in grafana_rule_group.slo_extra.rule : r.name => [r.labels, r.for, r.is_paused, r.no_data_state]
      } == {
      "unverified-figures"           = [tomap({ severity = "page", sereno_env = "prod" }), "0s", false, "OK"]
      "api-down"                     = [tomap({ severity = "page", sereno_env = "prod" }), "4m", false, "OK"]
      "worker-activity-failure-rate" = [tomap({ severity = "notify", sereno_env = "prod" }), "0s", false, "OK"]
      "first-number-p50"             = [tomap({ severity = "notify", sereno_env = "prod" }), "15m", false, "OK"]
    }
    error_message = "Each rule has its severity, pending period and environment, and silence is not an alert."
  }

  assert {
    condition = {
      for r in grafana_rule_group.slo_extra.rule : r.name => jsondecode(r.data[0].model).expr
      } == {
      "unverified-figures"           = "sum(increase(unverified_figure_sent_total{deployment_environment_name=\"prod\"}[5m]))"
      "api-down"                     = "max(probe_success{job=\"api-readyz\",instance=\"https://api.sereno.finance/healthz\"})"
      "worker-activity-failure-rate" = "sum by (service_version) (rate(temporal_activity_execution_failed_total{deployment_environment_name=\"prod\",job=\"worker\"}[10m])) / sum by (service_version) (rate(temporal_activity_execution_latency_seconds_count{deployment_environment_name=\"prod\",job=\"worker\"}[10m]))"
      "first-number-p50"             = "histogram_quantile(0.5, sum by (le) (rate(first_number_latency_seconds_bucket{deployment_environment_name=\"prod\"}[1h])))"
    }
    error_message = "Each rule queries its own environment's signal."
  }

  assert {
    condition = {
      for r in grafana_rule_group.slo_extra.rule : r.name => [
        jsondecode(r.data[1].model).conditions[0].evaluator.type,
        jsondecode(r.data[1].model).conditions[0].evaluator.params[0],
      ]
      } == {
      "unverified-figures"           = ["gt", 0]
      "api-down"                     = ["lt", 1]
      "worker-activity-failure-rate" = ["gt", 0.05]
      "first-number-p50"             = ["gt", 180]
    }
    error_message = "Zero unverified figures, both probes failing, more than 5 % failed activities, a median above 3 minutes."
  }

  assert {
    condition     = grafana_rule_group.slo_extra.name == "slo-extra" && grafana_rule_group.slo_extra.folder_uid == "sereno-prod" && grafana_folder.this.uid == "sereno-prod"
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
      && grafana_synthetic_monitoring_check.api_readyz[0].target == "https://api.sereno.finance/healthz"
      && grafana_synthetic_monitoring_check.api_readyz[0].enabled == true
      && one(one(grafana_synthetic_monitoring_check.api_readyz[0].settings).http).method == "GET"
    )
    error_message = "A live environment probes GET /healthz every 2 minutes from two probes."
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
      && grafana_synthetic_monitoring_check.api_readyz[0].target == "https://api.staging.sereno.finance/healthz"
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
    condition     = alltrue([for r in grafana_rule_group.slo_extra.rule : r.labels.sereno_env == "staging" && !r.is_paused])
    error_message = "Staging's rules run and carry their environment."
  }

  assert {
    condition = alltrue(concat(
      [for s in grafana_slo.this : strcontains(s.query[0].freeform[0].query, "deployment_environment_name=\"staging\"") && !strcontains(s.query[0].freeform[0].query, "prod")],
      [for r in grafana_rule_group.slo_extra.rule : strcontains(r.data[0].model, "staging") && !strcontains(r.data[0].model, "prod")],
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
      toset([for r in grafana_rule_group.slo_extra.rule : r.name]) == toset(["unverified-figures", "worker-activity-failure-rate", "first-number-p50"])
      && alltrue([for r in grafana_rule_group.slo_extra.rule : r.is_paused])
    )
    error_message = "A disabled environment has no api-down rule, and its other rules are paused."
  }
}
