# secrets

Secrets Manager entries for one stack, `sereno/<stack>/<key>`, encrypted with the AWS managed key `aws/secretsmanager` (ADR 0006), and the function that rotates the Temporal API key.

No value ever passes through Terraform: the module creates empty secrets, and the rotation function or an operator writes their values. The custom checkov check `CKV_SERENO_1` (`infra/policies`) rejects any resource that would store a secret in the state.

| Key | Written by | Read by |
| --- | --- | --- |
| `temporal/api-key` | rotation function, on creation and every 30 days | host |
| `temporal/codec-key` | operator | host |
| `whatsapp/system-user-token` | operator | host |
| `whatsapp/app-secret` | operator | host |
| `grafana/tokens` | operator | host |

The rotation function authenticates to Temporal Cloud with the Namespace Admin key stored in bootstrap (`temporal_rotator_secret_arn`). That key is not part of `secret_arns`, so the host is never granted it.

Services re-read these secrets at least hourly. After a rotation the previous Temporal key stays valid for one more cycle, so a service that re-reads in time never holds a revoked key.

## Loading a manual secret

Write the value from a file, never from the command line, and tag when it expires (`YYYY-MM-DD`, or `never` for credentials that do not expire, such as the WhatsApp system user token):

```sh
aws secretsmanager put-secret-value --secret-id sereno/<stack>/whatsapp/app-secret --secret-string file://app-secret
aws secretsmanager tag-resource --secret-id sereno/<stack>/whatsapp/app-secret --tags Key=expires-at,Value=never
```

The `expires-at` tag is written outside Terraform, so the roots list it in the AWS provider's `ignore_tags`.

The codec key is 32 random bytes in standard base64 (`openssl rand -base64 32 > codec-key`, tagged `expires-at=never`). Workers write its id into every payload's metadata, so they receive the secret name (`secret_names["temporal/codec-key"]`), never its ARN (ADR 0005).
