output "contract" {
  description = "Value of each SSM contract parameter, by key under /sereno/<stack>/; empty while disabled."
  value       = local.contract
}

output "api_url" {
  description = "Public URL of the stack's API; null while disabled."
  value       = var.enabled ? "https://${module.dns[0].api_domain}" : null
}

output "host_instance_id" {
  description = "Instance id of the stack's host, the target of SSM commands; null while disabled."
  value       = one(module.host[*].instance_id)
}

output "sentry_dsns" {
  description = "Public DSN of each Sentry project (api, worker, web). Staging takes prod's as its sentry_dsns."
  value       = local.sentry_dsns
}
