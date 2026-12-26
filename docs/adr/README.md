# Architecture decision records

Infrastructure decisions are recorded in [MADR 4](https://adr.github.io/madr/) format. `check.sh` enforces the required sections, a cost table for 0, 1,000 and 5,000 users, measurable upgrade triggers and dated sources; run it with `bash docs/adr/check.sh`.

| ADR                                                 | Status   | Decision                                                                                        |
| --------------------------------------------------- | -------- | ----------------------------------------------------------------------------------------------- |
| [0001](0001-cloud-provider-and-region.md)           | accepted | AWS in us-east-1, backups in us-east-2; São Paulo exceeds the latency limit                     |
| [0002](0002-confidential-compute.md)                | accepted | Nitro Enclaves on an m7g.large, data key bound to PCR0 and PCR8                                 |
| [0003](0003-postgres.md)                            | accepted | RDS for PostgreSQL 18, single-AZ db.t4g.small, pg_partman through pg_cron                       |
| [0004](0004-cache-and-rate-limiting.md)             | accepted | No dedicated cache: sessions, rate limits and cost guards in PostgreSQL or process memory       |
| [0005](0005-workflow-engine-and-worker-language.md) | accepted | Temporal Cloud over its public endpoint with API keys, Rust workers, encrypted payloads         |
| [0006](0006-key-management-and-secrets.md)          | accepted | Four customer-managed KMS keys, three replicated to us-east-2, Secrets Manager, IAM auth to RDS |
| [0007](0007-object-storage.md)                      | accepted | S3 with SSE-KMS, bucket keys, versioning and per-user encryption in the application             |
| [0008](0008-web-hosting.md)                         | accepted | Vercel Pro with Functions in iad1; the web reaches product data only through the API            |
| [0009](0009-observability-provider.md)              | accepted | Grafana Cloud Free and Sentry Developer in US regions, no personal data in telemetry            |
| [0010](0010-whatsapp-cloud-api.md)                  | accepted | WhatsApp Cloud API directly with Meta, system user token, local storage off                     |
| [0011](0011-launch-topology.md)                     | accepted | One m7g.large in one zone, only 443 open, Caddy TLS, Cloudflare DNS, staging on demand          |
