# Staging's namespace and service accounts outlive its sessions: the rotator's API key is created by hand once
# (infra/README.md), and every session's stack reads this state. Never destroyed with the staging stack.
provider "temporalcloud" {}

module "temporal" {
  source = "../../modules/temporal"

  env   = "staging"
  stack = "staging"
}

output "namespace" {
  description = "Full namespace id of staging."
  value       = module.temporal.namespace
}

output "address" {
  description = "gRPC endpoint of the staging namespace."
  value       = module.temporal.address
}

output "service_account_id" {
  description = "Service account of staging's workers and API."
  value       = module.temporal.service_account_id
}

output "rotator_service_account_id" {
  description = "Namespace Admin service account of staging's rotation function; its key goes in sereno/staging/temporal/rotator-api-key."
  value       = module.temporal.rotator_service_account_id
}
