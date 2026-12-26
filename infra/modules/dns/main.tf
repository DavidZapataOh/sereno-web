locals {
  zone = "sereno.finance"

  # Computed from the stack, not from the records, so consumers of the hostnames do not depend on this module's resources.
  label_suffix = var.stack == "prod" ? "" : ".${var.stack}"
  hostnames = {
    for service in ["api", "auth", "mcp", "otel"] :
    service => "${service}${local.label_suffix}.${local.zone}"
  }

  # Let's Encrypt issues for Caddy on the host and for Vercel (the landing); Vercel asks for no other CA.
  # https://vercel.com/docs/domains/troubleshooting#missing-caa-records (checked 2026-11-17)
  caa = {
    issue = { tag = "issue", value = "letsencrypt.org" }
    iodef = { tag = "iodef", value = "mailto:accounts@sereno.finance" }
  }
}

# TLS terminates on the host, so the records are DNS only (https://developers.cloudflare.com/dns/proxy-status/).
resource "cloudflare_dns_record" "host" {
  for_each = local.hostnames

  zone_id = var.zone_id
  name    = each.value
  type    = "A"
  content = var.ipv4
  ttl     = 300
  proxied = false
  comment = "sereno ${var.stack} ${each.key}"
}

# The apex is shared by every stack. DNSSEC is deliberately not managed here: the zone is already signed and its DS is
# published at the registry, so destroying a zone DNSSEC resource would break resolution for the whole domain.
resource "cloudflare_dns_record" "caa" {
  for_each = var.manage_zone_settings ? local.caa : {}

  zone_id = var.zone_id
  name    = local.zone
  type    = "CAA"
  ttl     = 3600
  data = {
    flags = 0
    tag   = each.value.tag
    value = each.value.value
  }
  comment = "sereno CAA ${each.key}"
}
