locals {
  is_prod = var.env == "prod"
}

# Reached over the public regional endpoint with TLS and API keys, never mTLS (ADR 0005).
# https://registry.terraform.io/providers/temporalio/temporalcloud/1.10.0/docs/resources/namespace
resource "temporalcloud_namespace" "this" {
  name           = "sereno-${var.stack}"
  regions        = [var.region]
  api_key_auth   = true
  retention_days = local.is_prod ? 30 : 1

  namespace_lifecycle = {
    enable_delete_protection = local.is_prod
  }

  # Both stacks keep their namespace: staging's outlives its sessions in infra/envs/staging-temporal.
  # Removing one on purpose is a reviewed change that drops this line first (infra/README.md).
  lifecycle {
    prevent_destroy = true
  }
}

# Namespace-scoped service accounts get only an implicit Read account role and can never reach another namespace.
# https://docs.temporal.io/cloud/manage-access/service-accounts#namespace-scoped-service-accounts
resource "temporalcloud_service_account" "worker" {
  name        = "sereno-${var.stack}-worker"
  description = "Workers and API of sereno-${var.stack}; its API key is rotated from Secrets Manager"

  namespace_scoped_access = {
    namespace_id = temporalcloud_namespace.this.id
    permission   = "write"
  }
}

# Namespace Admins can create and delete API keys of the namespace-scoped service accounts they administer, so the
# rotation function never needs the account admin key (https://docs.temporal.io/cloud/api-keys).
resource "temporalcloud_service_account" "rotator" {
  name        = "sereno-${var.stack}-key-rotator"
  description = "Rotation function of sereno-${var.stack}; manages the workers' API keys"

  namespace_scoped_access = {
    namespace_id = temporalcloud_namespace.this.id
    permission   = "admin"
  }

  # The rotator's API key, loaded by hand into Secrets Manager, is bound to this account.
  lifecycle {
    prevent_destroy = true
  }
}
