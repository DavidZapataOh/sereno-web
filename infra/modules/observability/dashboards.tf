# Each environment gets its own copy of the dashboards in its folder, with a fixed uid. The JSON files are
# Grafana exports without id and uid; their hidden variables (env, the data sources, the probed URL) and the
# SLO list are set here, so the files name no environment and no data source UID.
data "grafana_data_source" "prometheus" {
  uid = var.datasource_uid
}

data "grafana_data_source" "usage" {
  uid = var.usage_datasource_uid
}

locals {
  # A data source variable lists data sources by name; an anchored regex on the pinned one's name leaves only it.
  datasource_regex = {
    for k, ds in { prometheus = data.grafana_data_source.prometheus, usage = data.grafana_data_source.usage } :
    k => "/^${replace(ds.name, "/([.*+?^$()|{}\\[\\]\\\\/])/", "\\$${1}")}$/"
  }

  dashboards = { for name in ["operations", "slo", "cost", "ledger"] : name => jsondecode(file("${path.module}/dashboards/${name}.json")) }

  dashboard_variables = {
    env          = { query = var.env, current = { text = var.env, value = var.env } }
    probe_target = { query = local.probe_target, current = { text = local.probe_target, value = local.probe_target } }
    datasource = {
      regex   = local.datasource_regex.prometheus
      current = { text = data.grafana_data_source.prometheus.name, value = var.datasource_uid }
    }
    usage = {
      regex   = local.datasource_regex.usage
      current = { text = data.grafana_data_source.usage.name, value = var.usage_datasource_uid }
    }
    # Custom variable "name : uuid": panels repeat per SLO, title it by name and query its recordings by UUID.
    slo = {
      query = join(",", [for name in sort(keys(grafana_slo.this)) : "${name} : ${grafana_slo.this[name].id}"])
      options = [
        for name in sort(keys(grafana_slo.this)) : { text = name, value = grafana_slo.this[name].id, selected = false }
      ]
      current = { text = ["All"], value = ["$__all"] }
    }
  }
}

resource "grafana_dashboard" "this" {
  for_each = local.dashboards

  folder = grafana_folder.this.uid
  config_json = jsonencode(merge(each.value, {
    uid = "sereno-${var.env}-${each.key}"
    templating = {
      list = [
        for v in each.value.templating.list : merge(v, try(local.dashboard_variables[v.name], {}))
      ]
    }
  }))
}
