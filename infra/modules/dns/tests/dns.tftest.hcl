mock_provider "cloudflare" {}

variables {
  zone_id              = "0123456789abcdef0123456789abcdef"
  stack                = "prod"
  ipv4                 = "203.0.113.10"
  manage_zone_settings = true
}

run "a_records_dns_only" {
  command = plan

  assert {
    condition = (
      length(cloudflare_dns_record.host) == 4
      && alltrue([for r in cloudflare_dns_record.host : r.type == "A" && r.proxied == false && r.content == var.ipv4])
    )
    error_message = "Four A records, DNS only, all pointing at the host."
  }
}

run "prod_names_are_bare" {
  command = plan

  assert {
    condition     = toset(output.hostnames) == toset(["api.sereno.finance", "auth.sereno.finance", "mcp.sereno.finance", "otel.sereno.finance"])
    error_message = "Prod hostnames sit directly under the zone apex."
  }

  assert {
    condition     = output.api_domain == "api.sereno.finance"
    error_message = "api_domain must be the prod API FQDN."
  }
}

run "names_follow_stack" {
  command = plan

  variables {
    stack                = "staging"
    manage_zone_settings = false
  }

  assert {
    condition     = toset([for r in cloudflare_dns_record.host : r.name]) == toset(["api.staging.sereno.finance", "auth.staging.sereno.finance", "mcp.staging.sereno.finance", "otel.staging.sereno.finance"])
    error_message = "Staging records must be api.staging, auth.staging, mcp.staging and otel.staging."
  }

  assert {
    condition     = output.api_domain == "api.staging.sereno.finance"
    error_message = "api_domain must follow the stack."
  }
}

run "caa_only_expected_issuers" {
  command = plan

  assert {
    condition = (
      length(cloudflare_dns_record.caa) == 2
      && alltrue([for r in cloudflare_dns_record.caa : r.name == "sereno.finance" && r.type == "CAA"])
      && toset([for r in cloudflare_dns_record.caa : "${r.data.tag} ${r.data.value}"]) == toset(["issue letsencrypt.org", "iodef mailto:accounts@sereno.finance"])
    )
    error_message = "Apex CAA must authorize only letsencrypt.org and report to accounts@sereno.finance."
  }
}

run "caa_only_in_prod" {
  command = plan

  variables {
    stack                = "staging"
    manage_zone_settings = false
  }

  assert {
    condition     = length(cloudflare_dns_record.caa) == 0
    error_message = "Only the prod stack manages the shared apex."
  }
}

run "rejects_bad_ipv4" {
  command = plan

  variables {
    ipv4 = "999.1.1.1"
  }

  expect_failures = [var.ipv4]
}
