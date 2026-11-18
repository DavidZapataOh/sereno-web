mock_provider "grafana" {
  override_during = plan

  mock_data "grafana_synthetic_monitoring_probes" {
    defaults = {
      probes = { Ohio = 11, SaoPaulo = 22, NorthVirginia = 33 }
    }
  }

  mock_data "grafana_oncall_users" {
    defaults = {
      users = [
        { id = "UADMIN", username = "founder", email = "founder@example.com", role = "admin" },
        { id = "UVIEW", username = "viewer", email = "viewer@example.com", role = "viewer" },
      ]
    }
  }
}

# The prod root's tfvars decide prod's mode; fixtures stand in for it in both states.
variables {
  grafana_url = "https://example.grafana.net"
  prod_tfvars = "tests/fixtures/prod-disabled.tfvars"
}

run "disabled_prod_is_dormant" {
  command = plan

  assert {
    condition     = output.environments == { staging = "session", prod = "dormant" }
    error_message = "staging runs in sessions; prod is dormant while envs/prod has enabled = false."
  }

  assert {
    condition     = output.synthetic_check_ids.prod == null
    error_message = "A disabled prod has no probe."
  }
}

run "enabled_prod_goes_live" {
  command = plan

  variables {
    prod_tfvars = "tests/fixtures/prod-enabled.tfvars"
  }

  assert {
    condition     = output.environments == { staging = "session", prod = "live" }
    error_message = "With enabled = true in envs/prod, prod is probed and alerts."
  }
}

run "prod_tfvars_defaults_to_the_prod_root" {
  command = plan

  variables {
    prod_tfvars = null
  }

  assert {
    condition     = output.environments.prod == (provider::terraform::decode_tfvars(file("../prod/terraform.tfvars")).enabled ? "live" : "dormant")
    error_message = "By default prod's mode comes from enabled in envs/prod/terraform.tfvars."
  }
}

run "staging_never_pages" {
  command = plan

  assert {
    condition = (
      [for p in grafana_notification_policy.this.policy : p.matcher] == [
        toset([{ label = "sereno_env", match = "=", value = "staging" }]),
        toset([{ label = "sereno_env", match = "=", value = "prod" }]),
      ]
    )
    error_message = "Two routes by environment, staging first, before any route that pages."
  }

  assert {
    condition = (
      grafana_notification_policy.this.policy[0].contact_point == "founder-notify"
      && length(grafana_notification_policy.this.policy[0].policy) == 0
      && !strcontains(jsonencode(grafana_notification_policy.this.policy[0]), "founder-page")
      && !strcontains(jsonencode(grafana_notification_policy.this.policy[0]), "github-web-rollback")
    )
    error_message = "Everything labeled sereno_env=staging goes to founder-notify and stops there."
  }

  assert {
    condition     = grafana_notification_policy.this.contact_point == "founder-notify"
    error_message = "Anything unmatched notifies; nothing pages by default."
  }
}

run "prod_routes_by_severity" {
  command = plan

  assert {
    condition = [
      for p in grafana_notification_policy.this.policy[1].policy : [p.matcher, p.contact_point, coalesce(p.continue, false)]
      ] == [
      [toset([{ label = "rollback", match = "=", value = "web" }]), "github-web-rollback", true],
      [toset([{ label = "severity", match = "=", value = "page" }]), "founder-page", false],
      [toset([{ label = "severity", match = "=", value = "notify" }]), "founder-notify", false],
    ]
    error_message = "In prod a web rollback request also continues to paging; page pages and notify notifies."
  }
}

run "irm_pages_with_important_notifications" {
  command = plan

  assert {
    condition = (
      grafana_oncall_escalation.notify_founder["founder-page"].important == true
      && grafana_oncall_escalation.notify_founder["founder-notify"].important == false
      && alltrue([for e in grafana_oncall_escalation.notify_founder : e.type == "notify_persons" && e.persons_to_notify == toset(["UADMIN"])])
    )
    error_message = "founder-page triggers the IRM admins' important notification rules; founder-notify the default ones."
  }

  assert {
    condition = (
      sort(keys(grafana_contact_point.irm)) == tolist(["founder-notify", "founder-page"])
      && alltrue([for k, c in grafana_contact_point.irm : c.name == k && length(c.oncall) == 1])
      && alltrue([for k, i in grafana_oncall_integration.this : i.type == "grafana_alerting" && i.name == k])
    )
    error_message = "Each contact point sends to its own Grafana Alerting integration in IRM."
  }
}

run "prod_alone_watches_the_stack" {
  command = plan

  assert {
    condition     = { for env, e in local.environments : env => [e.ai_daily_spend_alert_usd, e.stack_alerts] } == { staging = [1, false], prod = [17, true] }
    error_message = "prod notifies above USD 17 of AI a day and alone watches the stack's free quota; staging notifies above USD 1."
  }
}
