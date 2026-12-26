output "folder_uid" {
  description = "Folder that holds the environment's SLOs and alert rules."
  value       = grafana_folder.this.uid
}

output "slo_uuids" {
  description = "UUID of each SLO, by contract name."
  value       = { for k, s in grafana_slo.this : k => s.id }
}

output "synthetic_check_id" {
  description = "Synthetic Monitoring check of the API, null while the environment is dormant."
  value       = one(grafana_synthetic_monitoring_check.api_readyz[*].id)
}
