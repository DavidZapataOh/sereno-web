locals {
  # One project per service serves every environment, told apart by the SDK's environment tag: the Developer plan's
  # 5,000 errors a month are shared by all projects (ADR 0009).
  platforms = {
    api    = "rust"
    worker = "rust"
    web    = "javascript-nextjs"
  }
}

resource "sentry_project" "this" {
  for_each = local.platforms

  organization = var.sentry_organization
  teams        = [var.sentry_team]
  name         = "sereno-${each.key}"
  slug         = "sereno-${each.key}"
  platform     = each.value

  # The client key is managed below, so the project has exactly one.
  default_key = false
}

resource "sentry_key" "this" {
  for_each = sentry_project.this

  organization = var.sentry_organization
  project      = each.value.slug
  name         = each.key
}
