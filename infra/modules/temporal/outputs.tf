output "namespace" {
  description = "Full namespace id, sereno-<stack>.<account>."
  value       = temporalcloud_namespace.this.id
}

output "address" {
  description = "gRPC endpoint for API key clients."
  value       = temporalcloud_namespace.this.endpoints.grpc_address
}

output "service_account_id" {
  description = "Service account of the workers and the API; the rotation function rotates its API key."
  value       = temporalcloud_service_account.worker.id
}

output "rotator_service_account_id" {
  description = "Namespace Admin service account of the rotation function. Its API key is created once by an operator and stored in bootstrap, never in the state."
  value       = temporalcloud_service_account.rotator.id
}
