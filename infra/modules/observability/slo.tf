# Every SLI is a freeform ratio of good to total events (https://grafana.com/docs/grafana-cloud/alerting-and-irm/slo/).
# Grafana SLO derives the burn-rate alerts from the objective: fast burn fires on 14.4x over 5 min and 1 h,
# or 6x over 30 min and 6 h; slow burn on 3x over 2 h and 24 h, or 1x over 6 h and 72 h
# (https://grafana.com/docs/grafana-cloud/observe-and-act/alert-and-measure-reliability/slo/set-up/configure-burn-rate-notifications/).
locals {
  # Mimir appends _total to every monotonic sum it receives over OTLP, including Caddy's request count,
  # which the Collector extracts from Caddy's histogram as a counter.
  caddy_requests = "caddy_http_request_duration_seconds_count_total"
  api_filter     = "${local.env_filter},host=\"${var.api_domain}\""
  web_filter     = "${local.env_filter},service_name=\"web\",span_kind=\"SPAN_KIND_SERVER\""

  slos = {
    # Caddy counts what clients receive, including an API that answers 502 because it is down; its active
    # health checks to the upstreams are not requests and never reach this metric.
    "api-availability" = {
      description = "Share of API requests that do not end in a 5xx, measured at Caddy on the API host."
      objective   = 0.995
      window      = "28d"
      query       = "sum(rate(${local.caddy_requests}{${local.api_filter},code!~\"5..\"}[$__rate_interval])) / sum(rate(${local.caddy_requests}{${local.api_filter}}[$__rate_interval]))"
    }
    "web-availability" = {
      description = "Share of web server requests that do not end in a 5xx."
      objective   = 0.999
      window      = "28d"
      query       = "sum(rate(traces_span_metrics_calls_total{${local.web_filter},sereno_status_class!=\"5xx\"}[$__rate_interval])) / sum(rate(traces_span_metrics_calls_total{${local.web_filter}}[$__rate_interval]))"
    }
    "first-number-latency" = {
      description = "Share of first numbers delivered within 10 minutes."
      objective   = 0.95
      window      = "7d"
      query       = "sum(rate(first_number_latency_seconds_bucket{${local.env_filter},le=\"600\"}[$__rate_interval])) / sum(rate(first_number_latency_seconds_count{${local.env_filter}}[$__rate_interval]))"
    }
    # Each path has its own threshold. `or vector(0)` keeps the sum defined while one path has no traffic.
    "whatsapp-reply-latency" = {
      description = "Share of WhatsApp replies within 5 s (deterministic) or 12 s (LLM)."
      objective   = 0.95
      window      = "7d"
      query       = "((sum(rate(whatsapp_reply_latency_seconds_bucket{${local.env_filter},path=\"deterministic\",le=\"5\"}[$__rate_interval])) or vector(0)) + (sum(rate(whatsapp_reply_latency_seconds_bucket{${local.env_filter},path=\"llm\",le=\"12\"}[$__rate_interval])) or vector(0))) / sum(rate(whatsapp_reply_latency_seconds_count{${local.env_filter}}[$__rate_interval]))"
    }
    "statements-reconciled" = {
      description = "Share of supported statements that reconcile."
      objective   = 0.995
      window      = "28d"
      query       = "sum(rate(statements_reconciled_total{${local.env_filter}}[$__rate_interval])) / sum(rate(statements_supported_total{${local.env_filter}}[$__rate_interval]))"
    }
    # "Per cycle" is approximated by 28 days.
    "deadline-alert-delivery" = {
      description = "Share of deadline alerts delivered before the deadline."
      objective   = 0.999
      window      = "28d"
      query       = "sum(rate(deadline_alert_delivered_before_due_total{${local.env_filter}}[$__rate_interval])) / sum(rate(deadline_alert_due_total{${local.env_filter}}[$__rate_interval]))"
    }
  }
}

resource "grafana_slo" "this" {
  for_each = local.slos

  name        = "${each.key} (${var.env})"
  description = each.value.description
  folder_uid  = grafana_folder.this.uid

  query {
    type = "freeform"
    freeform {
      query = each.value.query
    }
  }

  objectives {
    value  = each.value.objective
    window = each.value.window
  }

  destination_datasource {
    uid = var.datasource_uid
  }

  label {
    key   = "sereno_env"
    value = var.env
  }

  dynamic "alerting" {
    for_each = local.alerting ? [1] : []

    content {
      label {
        key   = "sereno_env"
        value = var.env
      }

      fastburn {
        label {
          key   = "severity"
          value = "page"
        }

        # A fast burn of the web's budget in prod asks the web repository to roll back.
        dynamic "label" {
          for_each = each.key == "web-availability" && var.env == "prod" ? [1] : []

          content {
            key   = "rollback"
            value = "web"
          }
        }
      }

      slowburn {
        label {
          key   = "severity"
          value = "notify"
        }
      }
    }
  }
}
