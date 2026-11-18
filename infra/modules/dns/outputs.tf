output "hostnames" {
  description = "FQDN of every API-side hostname."
  value       = values(local.hostnames)
}

output "api_domain" {
  description = "FQDN of the API for this stack."
  value       = local.hostnames["api"]
}
