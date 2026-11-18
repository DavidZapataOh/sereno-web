mock_provider "sentry" {
  override_during = plan

  mock_resource "sentry_key" {
    defaults = {
      dsn = {
        public = "https://0123456789abcdef0123456789abcdef@o1.ingest.us.sentry.io/1"
      }
    }
  }
}

variables {
  sentry_organization = "sereno-kx"
  sentry_team         = "sereno"
}

run "one_project_per_service" {
  command = plan

  assert {
    condition     = sort(keys(sentry_project.this)) == tolist(["api", "web", "worker"])
    error_message = "One Sentry project per service: api, worker and web."
  }

  assert {
    condition = (
      sentry_project.this["api"].platform == "rust"
      && sentry_project.this["worker"].platform == "rust"
      && sentry_project.this["web"].platform == "javascript-nextjs"
    )
    error_message = "api and worker are Rust; web is Next.js."
  }

  assert {
    condition = alltrue([
      for p in sentry_project.this :
      p.organization == "sereno-kx" && p.teams == toset(["sereno"]) && p.default_key == false
    ])
    error_message = "Every project belongs to the team and has no unmanaged default key."
  }
}

run "one_key_per_project" {
  command = plan

  assert {
    condition = (
      sort(keys(sentry_key.this)) == tolist(["api", "web", "worker"])
      && alltrue([for k, key in sentry_key.this : key.project == sentry_project.this[k].slug && key.organization == "sereno-kx"])
    )
    error_message = "Each project has exactly one client key, managed here."
  }

  assert {
    condition = (
      sort(keys(output.sentry_dsns)) == tolist(["api", "web", "worker"])
      && alltrue([for dsn in values(output.sentry_dsns) : startswith(dsn, "https://")])
    )
    error_message = "sentry_dsns maps each service to its public DSN."
  }
}
