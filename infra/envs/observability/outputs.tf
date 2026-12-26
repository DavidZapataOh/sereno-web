output "environments" {
  description = "How each environment runs: live, session or dormant."
  value       = { for env, e in local.environments : env => e.mode }
}

output "synthetic_check_ids" {
  description = "Synthetic Monitoring check of each environment's API; null while dormant."
  value       = { for env, m in module.observability : env => m.synthetic_check_id }
}
