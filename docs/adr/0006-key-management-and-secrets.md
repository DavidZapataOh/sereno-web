---
status: accepted
date: 2026-11-17
---

# Key management and secrets: three customer-managed KMS keys and Secrets Manager

## Context and Problem Statement

Sereno encrypts each user's records and documents with keys that only its own services can use. Backups are copied to a second region and must stay decryptable there. The services also hold a few third-party credentials (the Temporal Cloud API key and codec key, the WhatsApp token) and connect to PostgreSQL. Which key service, how many keys, and where do the secrets live, at the lowest cost that keeps these properties?

## Considered Options

- AWS KMS customer-managed keys with AWS Secrets Manager
- AWS KMS with Systems Manager Parameter Store `SecureString` parameters for secrets
- HashiCorp Vault
- AWS CloudHSM

## Decision Outcome

Chosen option: AWS KMS with Secrets Manager, because the hierarchical keyring that gives each person a key is built on it, it already encrypts RDS, S3 and DynamoDB natively, and Secrets Manager rotates the RDS master password without code.

Keys, all symmetric with `AWS_KMS` origin and automatic rotation enabled:

| Key        | Protects                                                    | Multi-Region replica in us-east-2 |
| ---------- | ----------------------------------------------------------- | --------------------------------- |
| `db`       | RDS storage, snapshots and automated backups                | yes, in `prod` only               |
| `objects`  | S3 documents and their replica (ADR 0007)                   | yes, in `prod` only               |
| `keystore` | the branch-key store of the hierarchical keyring (per user) | yes, in `prod` only               |

- The primary keys live in us-east-1 (ADR 0001). The replicas exist so that the backups copied to us-east-2 stay decryptable if us-east-1 is lost. Rotation is set on the primary key and KMS copies it to the replicas.
- Secrets use the AWS managed key `aws/secretsmanager`, which costs nothing and AWS rotates every year. CloudWatch Logs uses its default server-side encryption (AES-256-GCM at rest), with no KMS key; associating a KMS key with a log group is optional.
- Secrets Manager holds the third-party credentials: 7 secrets per stack (the Temporal API key and codec key, the WhatsApp system user token and app secret, the Grafana tokens, the telemetry keys and the key that hashes user ids in telemetry) plus the Temporal rotator's key in the bootstrap configuration, 8 per account. At launch the API, the worker and the Collector run on one server and share its instance role (ADR 0011), so the isolation boundary for secrets is the host: the role may read only the secrets that host needs, and every service on it can read all of them. Each service re-reads its secrets at least every hour, so a rotated Temporal API key reaches it while the previous key is still valid. At most two valid Temporal API keys are stored, plus at most one unrecorded key per crashed rotation that expires on its own within 75 days (ADR 0005). The key of the Temporal rotator (ADR 0005) is a separate secret in the bootstrap configuration, read only by the rotation function; the instance role is never granted it.
- The fingerprint that keeps one identity document from having two accounts is an HMAC under a key common to everybody, kept in the key store and encrypted by `keystore` like the others. An HMAC key of its own in KMS would never leave it, but costs USD 1 a month and as much again for its replica, and protects no better a stolen copy of the database, which is what the fingerprint is for. The price is that the key is in the memory of the services: whoever takes over the host could take it, and there they can already open what people have sealed.
- Receipts of the tax engine are signed with Ed25519 under a key kept the same way, for the same reason: a signing key of its own in KMS costs USD 1 a month, as much again for its replica, and USD 0.15 per 10,000 signatures. The price is higher here: whoever takes over the host could copy the key and forge receipts from then on, dated before it was replaced, while with KMS they could only sign while they are in. After a theft, the signatures of that key prove nothing by themselves, and what counts is the receipts we kept. Each receipt names the key that signed it, so moving to a new key, or to KMS, leaves the earlier receipts valid.
- RDS manages the master user password in Secrets Manager and rotates it every 7 days by default. The API and the workers do not use that password: they sign in with IAM database authentication over TLS, proven in ADR 0003.
- Staging has its own `db`, `objects` and `keystore` keys, without replicas, created with each staging session and scheduled for deletion when it ends, so a staging image never uses a production key.

`scripts/vault/aws-drill.sh` tries the `keystore` and `objects` paths against KMS, DynamoDB and S3 themselves, with a replica.

### Consequences

- Good, because KMS API calls are logged in CloudTrail.
- Good, because the multi-Region replicas keep the cross-region backups decryptable without exporting key material.
- Good, because the API and the workers hold no database password: they use IAM authentication tokens, which live 15 minutes.
- Good, because the Temporal rotation function holds a Namespace Admin key, not the Temporal account admin key, so a compromise of an AWS account does not yield Temporal account admin.
- Bad, because IAM database authentication needs between 300 and 1,000 MiB of extra memory on the database instance, according to AWS. A `db.t4g.micro` has 1 GiB and ran out of it in the drill of ADR 0003, so the launch class is `db.t4g.small`, with 2 GiB, and memory on the database is watched from the first day.
- Bad, because the key administrator role can still change a key policy, and the server decrypts what it serves; the product does not claim that operators cannot see user data.
- Bad, because secrets use an AWS managed key, whose policy Sereno cannot change, and log encryption is managed by CloudWatch Logs without a KMS key, so neither has a key policy or KMS audit trail of Sereno's own.
- Bad, because every service on the launch server can read every secret the instance role allows; a compromise of one service exposes the secrets of all of them.
- Bad, because the branch-key store table in DynamoDB and the rotated key versions are not in the cost model yet.

### Confirmation

`infra/modules/kms/tests/kms.tftest.hcl` asserts one key per purpose, rotation, the replicas and that only the break-glass role may delete a prod key.

## Cost

Keys and secrets per scenario, lean profile, us-east-1, USD per month (cost model of 2026-12-27). The KMS line is 6 keys (3 primary keys and 3 replicas) at USD 1 each plus requests; the Secrets Manager line is prod's 7 secrets at USD 0.40 each plus API calls. The rotator's key, USD 0.40 a month, is not modelled; nor are staging's 8 secrets, at most USD 3.20 a month. The staging keys are counted with staging.

| Users | KMS (prod) | Secrets Manager | Staging keys | Total |
| ----- | ---------: | --------------: | -----------: | ----: |
| 0     |       6.00 |            3.30 |         2.00 | 11.30 |
| 1,000 |       6.30 |            3.30 |         2.00 | 11.60 |
| 5,000 |       7.50 |            3.30 |         2.00 | 12.80 |

The staging column is the cost model's 2 keys for a full month. Staging actually creates 3 keys per session and KMS bills a key by the hour only until it is scheduled for deletion, so at most 40 staging hours a month cost about USD 0.16; the column is an upper bound.

Alternatives: Parameter Store, HashiCorp Vault and CloudHSM are not in the cost model. Either would replace only Secrets Manager: the keyring and the storage encryption need KMS. Vault would also be one more service to run, unseal and back up. CloudHSM would need a KMS custom key store, and KMS does not rotate keys in a custom key store automatically.

## Upgrade Triggers

- None: no scale-driven upgrade; revisit on the first contract or audit that requires customer-managed keys for logs and secrets.
- Give each service its own role and secrets when services move to separate hosts or ECS task roles, at the latest with the second server at 12,560 users (ADR 0011).

## More Information

- Automatic and on-demand rotation, rotation of multi-Region keys, and billing of the first two rotations: https://docs.aws.amazon.com/kms/latest/developerguide/rotate-keys.html (accessed 2026-11-17)
- Multi-Region keys: https://docs.aws.amazon.com/kms/latest/developerguide/multi-region-keys-overview.html (accessed 2026-11-17)
- RDS-managed master user password in Secrets Manager, rotated every 7 days by default: https://docs.aws.amazon.com/AmazonRDS/latest/UserGuide/rds-secrets-manager.html (accessed 2026-11-17)
- IAM database authentication for RDS: https://docs.aws.amazon.com/AmazonRDS/latest/UserGuide/UsingWithRDS.IAMDBAuth.html (accessed 2026-11-17)
- Hierarchical keyring and its branch-key store: https://docs.aws.amazon.com/database-encryption-sdk/latest/devguide/use-hierarchical-keyring.html (accessed 2026-11-17)
- CloudWatch Logs default encryption and optional KMS keys: https://docs.aws.amazon.com/AmazonCloudWatch/latest/logs/encrypt-log-data-kms.html (accessed 2026-11-17)
- KMS pricing, hourly proration and no charge for keys scheduled for deletion: https://aws.amazon.com/kms/pricing/ (accessed 2026-11-17)
- KMS key and request prices, us-east-1: https://pricing.us-east-1.amazonaws.com/offers/v1.0/aws/awskms/current/us-east-1/index.json (accessed 2026-11-17)
- Secrets Manager prices, us-east-1: https://pricing.us-east-1.amazonaws.com/offers/v1.0/aws/AWSSecretsManager/current/us-east-1/index.json (accessed 2026-11-17)
