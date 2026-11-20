variable "env" {
  description = "Environment: staging restores and backs up Caddy's certificates in the artifacts bucket."
  type        = string

  validation {
    condition     = contains(["prod", "staging"], var.env)
    error_message = "env must be prod or staging."
  }
}

variable "stop_at_expiry" {
  description = "Staging only: a timer on the host powers it off (the instance stops) once its sereno:expires-at tag has passed, read through instance metadata tags. The backstop for a session the scheduled sweep does not end."
  type        = bool
  default     = false

  validation {
    condition     = !var.stop_at_expiry || var.env == "staging"
    error_message = "Only staging stops at an expiry; prod never stops itself."
  }
}

variable "stack" {
  description = "Stack name used in resource names."
  type        = string
}

variable "instance_type" {
  description = "Instance type; m7g.large is the smallest Graviton size with Nitro Enclaves (ADR 0002)."
  type        = string
  default     = "m7g.large"
}

variable "root_volume_gb" {
  description = "Size of the encrypted gp3 root volume, in GiB."
  type        = number
  default     = 40
}

variable "enclave_cpu_count" {
  description = "vCPUs the Nitro Enclaves allocator reserves for the enclave."
  type        = number
  default     = 1
}

variable "enclave_memory_mib" {
  description = "Memory the Nitro Enclaves allocator reserves for the enclave, in MiB."
  type        = number
  default     = 4096
}

variable "caddy_version" {
  description = "Caddy release installed from GitHub; infra/host/tests/validate.sh validates the Caddyfile with the same version."
  type        = string
  default     = "2.11.7"

  validation {
    condition     = can(regex("^[0-9]+\\.[0-9]+\\.[0-9]+$", var.caddy_version))
    error_message = "caddy_version must be an exact x.y.z release."
  }
}

variable "caddy_sha256" {
  description = "SHA-256 of caddy_<version>_linux_arm64.tar.gz from the GitHub release."
  type        = string
  default     = "d8fc6d179a5d283028a472a5618564f6ad8a86fed513e64f032b3b0b7cc45e42"

  validation {
    condition     = can(regex("^[0-9a-f]{64}$", var.caddy_sha256))
    error_message = "caddy_sha256 must be a lowercase hex SHA-256."
  }
}

variable "otelcol_version" {
  description = "otelcol-contrib release installed from GitHub; infra/collector/collector.yaml is tested against the same version."
  type        = string
  default     = "0.164.0"

  validation {
    condition     = can(regex("^[0-9]+\\.[0-9]+\\.[0-9]+$", var.otelcol_version))
    error_message = "otelcol_version must be an exact x.y.z release."
  }
}

variable "otelcol_sha256" {
  description = "SHA-256 of otelcol-contrib_<version>_linux_arm64.tar.gz, from the release's .sha256 file."
  type        = string
  default     = "8bd4a7f443405522a2175cc1a8675f9e99cc047c7181b73461efd08efbba38d3"

  validation {
    condition     = can(regex("^[0-9a-f]{64}$", var.otelcol_sha256))
    error_message = "otelcol_sha256 must be a lowercase hex SHA-256."
  }
}

variable "temporal_cli_version" {
  description = "Temporal CLI release installed from GitHub; sereno-worker-rollout runs it, and infra.yml's worker drill uses the same version."
  type        = string
  default     = "1.10.0"

  validation {
    condition     = can(regex("^[0-9]+\\.[0-9]+\\.[0-9]+$", var.temporal_cli_version))
    error_message = "temporal_cli_version must be an exact x.y.z release."
  }
}

variable "temporal_cli_sha256" {
  description = "SHA-256 of temporal_cli_<version>_linux_arm64.tar.gz from the GitHub release's checksums."
  type        = string
  default     = "6e526d2f089bf5acead2129f1f63e303b848410d5d9d86b9255359dcea6eaaa8"

  validation {
    condition     = can(regex("^[0-9a-f]{64}$", var.temporal_cli_sha256))
    error_message = "temporal_cli_sha256 must be a lowercase hex SHA-256."
  }
}

variable "sampling_percentage" {
  description = "Share of the ordinary traces the Collector keeps; errors and slow traces are always kept. Null: 10 in prod, 100 in staging."
  type        = number
  default     = null

  validation {
    condition     = var.sampling_percentage == null || try(var.sampling_percentage > 0 && var.sampling_percentage <= 100, false)
    error_message = "sampling_percentage must be greater than 0 and at most 100."
  }
}

variable "grafana_otlp_endpoint" {
  description = "OTLP endpoint of the Grafana Cloud stack, where the Collector exports."
  type        = string

  validation {
    condition     = can(regex("^https://[a-z0-9.-]+/otlp$", var.grafana_otlp_endpoint))
    error_message = "grafana_otlp_endpoint must be the stack's https://<host>/otlp endpoint."
  }
}

variable "grafana_instance_id" {
  description = "Instance id of the Grafana Cloud stack, the user of the Collector's basic auth."
  type        = string

  validation {
    condition     = can(regex("^[0-9]+$", var.grafana_instance_id))
    error_message = "grafana_instance_id must be the stack's numeric instance id."
  }
}

variable "grafana_url" {
  description = "URL of the Grafana Cloud stack, whose alert rules the API canary reads before and while it moves traffic."
  type        = string

  validation {
    condition     = can(regex("^https://[a-z0-9-]+\\.grafana\\.net$", var.grafana_url))
    error_message = "grafana_url must be the stack's https://<stack>.grafana.net URL."
  }
}

variable "acme_email" {
  description = "Account email Let's Encrypt writes to about the host's certificates."
  type        = string
  default     = "accounts@sereno.finance"
}

variable "service_env" {
  description = "Environment contract of the services, written to /etc/sereno/env. Ids and names only, never secret values: services read secrets from Secrets Manager by id and re-read them at least hourly."
  type        = map(string)

  validation {
    condition = alltrue([
      for k, v in var.service_env :
      can(regex("^[A-Z][A-Z0-9_]*$", k)) && !strcontains(v, "\n") && !contains(local.reserved_env, k)
    ])
    error_message = "service_env keys must be upper snake case, values single-line, and PORT, DATABASE_USER and DATABASE_HOST/PORT/NAME are set by the module and the units."
  }

  # The codec key id is written into every encrypted payload, so it must outlive the secret's ARN (ADR 0005).
  validation {
    condition     = alltrue([for k, v in var.service_env : !endswith(k, "_SECRET_ID") || !startswith(v, "arn:")])
    error_message = "Every *_SECRET_ID holds a secret name, never an ARN."
  }
}

variable "subnet_id" {
  description = "Public subnet of the host (network.public_subnet_id)."
  type        = string
}

variable "security_group_id" {
  description = "Security group of the host (network.host_security_group_id)."
  type        = string
}

variable "az" {
  description = "Zone of the host subnet (network.az), in the provider's region."
  type        = string
}

variable "db_resource_id" {
  description = "RDS instance resource id, the <id> in rds-db:connect ARNs (database.resource_id)."
  type        = string
}

variable "db_endpoint" {
  description = "RDS hostname, without the port (database.endpoint)."
  type        = string

  validation {
    condition     = !strcontains(var.db_endpoint, ":")
    error_message = "db_endpoint is a hostname; the port goes in db_port."
  }
}

variable "db_port" {
  description = "RDS port (database.port)."
  type        = number
}

variable "db_name" {
  description = "Application database name (database.db_name)."
  type        = string
}

variable "bucket_arns" {
  description = "Stack bucket ARNs by purpose (storage.bucket_arns); the host reads and writes documents."
  type        = map(string)

  validation {
    condition     = contains(keys(var.bucket_arns), "documents")
    error_message = "bucket_arns must include documents."
  }
}

variable "artifacts_bucket_name" {
  description = "Persistent artifacts bucket of the account (bootstrap): releases/ and, in staging, caddy/."
  type        = string
}

variable "artifacts_region" {
  description = "Region of the artifacts bucket; null when it is the provider's region. A host in the recovery region sets it while the bucket it reads lives elsewhere."
  type        = string
  default     = null
}

variable "artifacts_bucket_arn" {
  description = "ARN of the artifacts bucket."
  type        = string
}

variable "kms_key_arns" {
  description = "KMS key ARNs by purpose (kms.key_arns). The host uses objects and keystore; the enclave key is only for the attested enclave."
  type        = map(string)

  validation {
    condition     = contains(keys(var.kms_key_arns), "objects") && contains(keys(var.kms_key_arns), "keystore")
    error_message = "kms_key_arns must include objects and keystore."
  }
}

variable "keystore_table_arn" {
  description = "Branch-key store table ARN (keystore.table_arn)."
  type        = string
}

variable "secret_arns" {
  description = "Secrets the host may read (secrets.secret_arns). Secret isolation is per host (ADR 0006); the Temporal rotator and admin keys never belong here."
  type        = map(string)

  validation {
    condition     = alltrue([for arn in values(var.secret_arns) : startswith(arn, "arn:aws:secretsmanager:") && !can(regex("/temporal/(rotator|admin)-api-key", arn))])
    error_message = "secret_arns must be Secrets Manager ARNs and must not include the Temporal rotator or admin API key."
  }

  validation {
    condition     = contains(keys(var.secret_arns), "grafana/tokens") && contains(keys(var.secret_arns), "telemetry/keys")
    error_message = "secret_arns must include grafana/tokens and telemetry/keys, the Collector's credentials."
  }
}

variable "hostnames" {
  description = "API-side hostnames (dns.hostnames): api, auth, mcp and otel."
  type        = list(string)

  validation {
    condition     = alltrue([for s in ["api", "auth", "mcp", "otel"] : length([for h in var.hostnames : h if startswith(h, "${s}.")]) == 1])
    error_message = "hostnames must hold exactly one api., auth., mcp. and otel. name."
  }
}
