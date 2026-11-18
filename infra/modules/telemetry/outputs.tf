output "sentry_dsns" {
  description = "Public DSN of each service (api, worker, web)."
  # Sentry documents the public DSN as safe to expose (https://docs.sentry.io/concepts/key-terms/dsn-explainer/).
  value = { for service, key in sentry_key.this : service => nonsensitive(key.dsn["public"]) }
}
