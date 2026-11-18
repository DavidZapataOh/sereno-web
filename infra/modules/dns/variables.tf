variable "zone_id" {
  description = "Cloudflare zone id of sereno.finance."
  type        = string
}

variable "stack" {
  description = "Stack name: prod uses bare hostnames (api), any other stack nests under it (api.staging)."
  type        = string
}

variable "ipv4" {
  description = "Public IPv4 of the host that terminates TLS."
  type        = string

  validation {
    condition     = can(regex("^((25[0-5]|2[0-4][0-9]|1[0-9]{2}|[1-9]?[0-9])\\.){3}(25[0-5]|2[0-4][0-9]|1[0-9]{2}|[1-9]?[0-9])$", var.ipv4))
    error_message = "ipv4 must be a dotted-quad IPv4 address."
  }
}

variable "manage_zone_settings" {
  description = "Manage the zone-wide apex records (CAA). Only the prod stack sets this; the apex is shared by every stack."
  type        = bool
}
