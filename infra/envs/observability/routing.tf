# The single notification policy tree of the stack. Every alert carries sereno_env (set by the module).
# github-web-rollback holds a GitHub token, so it is created outside Terraform, before the first apply, by
# infra/scripts/grafana-rollback-contact-point.sh; this tree refers to it by name.
locals {
  rollback_contact_point = "github-web-rollback"
}

resource "grafana_notification_policy" "this" {
  contact_point = grafana_contact_point.irm["founder-notify"].name
  group_by      = ["grafana_folder", "alertname", "sereno_env"]

  # Staging never pages and never rolls anything back.
  policy {
    matcher {
      label = "sereno_env"
      match = "="
      value = "staging"
    }
    contact_point = grafana_contact_point.irm["founder-notify"].name
  }

  policy {
    matcher {
      label = "sereno_env"
      match = "="
      value = "prod"
    }
    contact_point = grafana_contact_point.irm["founder-notify"].name

    # Asks the web repository to roll back, then goes on to page.
    policy {
      matcher {
        label = "rollback"
        match = "="
        value = "web"
      }
      contact_point = local.rollback_contact_point
      continue      = true
    }

    policy {
      matcher {
        label = "severity"
        match = "="
        value = "page"
      }
      contact_point = grafana_contact_point.irm["founder-page"].name
    }

    policy {
      matcher {
        label = "severity"
        match = "="
        value = "notify"
      }
      contact_point = grafana_contact_point.irm["founder-notify"].name
    }
  }
}
