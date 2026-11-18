# Grafana IRM pages the founder. Phone calls and SMS to Colombia are not in the free plan
# (https://grafana.com/docs/grafana-cloud/observe-and-act/respond-to-incidents/notify-responders/phone-and-sms/supported-countries/),
# so founder-page triggers the important notification rules (mobile app, critical push that overrides Do Not
# Disturb) and founder-notify the default ones (mobile app push). Each IRM user sets those rules in IRM.
data "grafana_oncall_users" "this" {}

locals {
  irm_admins = [for u in data.grafana_oncall_users.this.users : u.id if u.role == "admin"]

  irm_routes = {
    "founder-page"   = { important = true }
    "founder-notify" = { important = false }
  }
}

resource "grafana_oncall_escalation_chain" "this" {
  for_each = local.irm_routes

  name = each.key
}

resource "grafana_oncall_escalation" "notify_founder" {
  for_each = local.irm_routes

  escalation_chain_id = grafana_oncall_escalation_chain.this[each.key].id
  type                = "notify_persons"
  persons_to_notify   = local.irm_admins
  important           = each.value.important
  position            = 0
}

resource "grafana_oncall_integration" "this" {
  for_each = local.irm_routes

  name = each.key
  type = "grafana_alerting"

  default_route {
    escalation_chain_id = grafana_oncall_escalation_chain.this[each.key].id
  }
}

# The integration URL accepts alerts from anyone who holds it, so the state that stores it stays in the
# management account's bucket, which only the founder reads.
resource "grafana_contact_point" "irm" {
  for_each = local.irm_routes

  name = each.key

  oncall {
    url = grafana_oncall_integration.this[each.key].link
  }
}
