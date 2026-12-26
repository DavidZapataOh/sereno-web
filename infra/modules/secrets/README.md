# secrets

Secrets Manager entries for one stack, `sereno/<stack>/<key>`, encrypted with the AWS managed key `aws/secretsmanager` (ADR 0006), and the function that rotates the Temporal API key.

No value ever passes through Terraform: the module creates empty secrets, and the rotation function or an operator writes their values. The custom checkov check `CKV_SERENO_1` (`infra/policies`) rejects any resource that would store a secret in the state.

| Key                          | Written by                                       | Read by                             |
| ---------------------------- | ------------------------------------------------ | ----------------------------------- |
| `temporal/api-key`           | rotation function, on creation and every 30 days | host                                |
| `temporal/codec-key`         | operator                                         | host                                |
| `whatsapp/system-user-token` | operator                                         | host                                |
| `whatsapp/app-secret`        | operator                                         | host                                |
| `grafana/tokens`             | operator (a staging session: `up`)               | host: the Collector, the API canary |
| `telemetry/keys`             | operator (a staging session: `up`)               | host: the Collector                 |
| `telemetry/user-hash-key`    | operator (a staging session: `up`)               | host: the API and the worker        |

The rotation function authenticates to Temporal Cloud with the Namespace Admin key stored in bootstrap (`temporal_rotator_secret_arn`). That key is not part of `secret_arns`, so the host is never granted it.

Services re-read these secrets at least hourly; the Collector reads its two only when it starts, so a new value takes `systemctl restart otelcol-secrets.service`, which restarts the Collector. After a rotation the previous Temporal key stays valid for one more cycle, so a service that re-reads in time never holds a revoked key.

## Loading a manual secret

Write the value from a file, never from the command line, and tag when it expires (`YYYY-MM-DD`, or `never` for credentials that do not expire, such as the WhatsApp system user token):

```sh
aws secretsmanager put-secret-value --secret-id sereno/<stack>/whatsapp/app-secret --secret-string file://app-secret
aws secretsmanager tag-resource --secret-id sereno/<stack>/whatsapp/app-secret --tags Key=expires-at,Value=never
```

The `expires-at` tag is written outside Terraform, so the roots list it in the AWS provider's `ignore_tags`.

The telemetry secrets hold:

- `grafana/tokens`: `{"api_token": "<token>", "alerting_read_token": "<token>"}`. `api_token` is a Grafana Cloud access policy token with the `metrics:write`, `logs:write` and `traces:write` scopes, which the Collector exports with. `alerting_read_token` is a token of a Grafana service account allowed only to read alert rules (role Viewer, or a custom role with `alert.rules:read`), with which `sereno-canary` reads the rules' state (`/api/prometheus/grafana/api/v1/rules`) before and during an API canary; without it a canary refuses to start. The OTLP endpoint, the instance id and the stack's URL are not secrets; they reach the host from Terraform (`grafana_otlp_endpoint`, `grafana_instance_id`, `grafana_url`).
- `telemetry/keys`: `{"otlp_bearer_token": "<token>"}`, `openssl rand -hex 32`. The web sends it with its traces, so the same value is the Vercel project's sensitive `OTEL_EXPORTER_OTLP_HEADERS` (`Authorization=Bearer <token>`), set with the Vercel CLI, never through Terraform. Only the Collector reads this secret.
- `telemetry/user-hash-key`: 32 random bytes in standard base64 (`openssl rand -base64 32`), the HMAC key of `sereno.user_hash`. The API and the worker read it at start and every hour; the Collector never does.

Write each as a file and load it with `--secret-string file://<file>`, or pipe it with `file:///dev/stdin`; tag all three `expires-at=never` and replace them by hand.

The codec key is 32 random bytes in standard base64 (`openssl rand -base64 32 > codec-key`, tagged `expires-at=never`). Workers write its id into every payload's metadata, so they receive the secret name (`secret_names["temporal/codec-key"]`), never its ARN (ADR 0005).
