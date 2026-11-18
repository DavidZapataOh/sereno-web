mock_provider "temporalcloud" {
  override_during = plan

  mock_resource "temporalcloud_namespace" {
    defaults = {
      id = "sereno-prod.a1b2c"
      endpoints = {
        grpc_address      = "us-east-1.aws.api.temporal.io:7233"
        mtls_grpc_address = ""
        web_address       = "https://cloud.temporal.io/namespaces/sereno-prod.a1b2c"
      }
    }
  }
}

override_resource {
  target          = temporalcloud_service_account.worker
  override_during = plan
  values = {
    id = "0123456789abcdef0123456789abcdef"
  }
}

override_resource {
  target          = temporalcloud_service_account.rotator
  override_during = plan
  values = {
    id = "fedcba9876543210fedcba9876543210"
  }
}

variables {
  env   = "prod"
  stack = "prod"
}

run "namespace_uses_api_keys_in_region" {
  command = plan

  assert {
    condition = (
      temporalcloud_namespace.this.name == "sereno-prod"
      && temporalcloud_namespace.this.regions == tolist(["aws-us-east-1"])
      && temporalcloud_namespace.this.api_key_auth == true
      && temporalcloud_namespace.this.accepted_client_ca == null
    )
    error_message = "The namespace must be sereno-<stack> in aws-us-east-1 with API key authentication and no mTLS CA."
  }

  assert {
    condition     = temporalcloud_namespace.this.retention_days == 30
    error_message = "Prod keeps 30 days of history."
  }

  assert {
    condition     = temporalcloud_namespace.this.namespace_lifecycle.enable_delete_protection == true
    error_message = "The prod namespace is protected against deletion."
  }

  assert {
    condition     = output.namespace == "sereno-prod.a1b2c" && output.address == "us-east-1.aws.api.temporal.io:7233"
    error_message = "The outputs are the full namespace id and its API key gRPC endpoint."
  }
}

run "staging_keeps_one_day_unprotected" {
  command = plan

  variables {
    env   = "staging"
    stack = "staging"
  }

  assert {
    condition = (
      temporalcloud_namespace.this.name == "sereno-staging"
      && temporalcloud_namespace.this.retention_days == 1
      && temporalcloud_namespace.this.namespace_lifecycle.enable_delete_protection == false
    )
    error_message = "Staging keeps 1 day of history and its namespace can be deleted."
  }
}

run "service_account_least_privilege" {
  command = plan

  assert {
    condition = (
      temporalcloud_service_account.worker.account_access == null
      && temporalcloud_service_account.worker.namespace_accesses == null
      && temporalcloud_service_account.worker.namespace_scoped_access.namespace_id == temporalcloud_namespace.this.id
      && temporalcloud_service_account.worker.namespace_scoped_access.permission == "write"
    )
    error_message = "The workers' service account is scoped to this namespace only, with write permission, no explicit account role and no other namespace access."
  }

  assert {
    condition     = output.service_account_id == temporalcloud_service_account.worker.id
    error_message = "service_account_id is the workers' service account, whose keys the rotation function manages."
  }
}

run "rotator_is_namespace_admin_only" {
  command = plan

  assert {
    condition = (
      temporalcloud_service_account.rotator.account_access == null
      && temporalcloud_service_account.rotator.namespace_accesses == null
      && temporalcloud_service_account.rotator.namespace_scoped_access.namespace_id == temporalcloud_namespace.this.id
      && temporalcloud_service_account.rotator.namespace_scoped_access.permission == "admin"
    )
    error_message = "The rotator is Namespace Admin of this namespace only: enough to manage the workers' API keys, never account admin."
  }

  assert {
    condition     = output.rotator_service_account_id == temporalcloud_service_account.rotator.id
    error_message = "rotator_service_account_id is the rotator's service account."
  }
}

run "rejects_unknown_env" {
  command = plan

  variables {
    env = "dev"
  }

  expect_failures = [var.env]
}
