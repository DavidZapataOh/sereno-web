---
status: accepted
date: 2026-11-17
---

# Key management and secrets: four customer-managed KMS keys and Secrets Manager

## Context and Problem Statement

Sereno encrypts each user's records and documents with keys that only its own services can use, and binds the key that decrypts raw documents to the measured enclave image (ADR 0002). Backups are copied to a second region and must stay decryptable there. The services also hold a few third-party credentials (the Temporal Cloud API key and codec key, the WhatsApp token) and connect to PostgreSQL. Which key service, how many keys, and where do the secrets live, at the lowest cost that keeps these properties?

## Considered Options

- AWS KMS customer-managed keys with AWS Secrets Manager
- AWS KMS with Systems Manager Parameter Store `SecureString` parameters for secrets
- HashiCorp Vault
- AWS CloudHSM

## Decision Outcome

Chosen option: AWS KMS with Secrets Manager, because KMS is the only option that can release a key to a Nitro Enclave on its attestation (ADR 0002), it already encrypts RDS, S3 and DynamoDB natively, and Secrets Manager rotates the RDS master password without code.

Keys, all symmetric with `AWS_KMS` origin and automatic rotation enabled:

| Key        | Protects                                                     | Multi-Region replica in us-east-2 |
| ---------- | ------------------------------------------------------------ | --------------------------------- |
| `db`       | RDS storage, snapshots and automated backups                 | yes, in `prod` only               |
| `objects`  | S3 documents and their replica (ADR 0007)                    | yes, in `prod` only               |
| `keystore` | the branch-key store of the hierarchical keyring (per user)  | yes, in `prod` only               |
| `enclave`  | the data key that only the measured enclave image can obtain | no                                |

- The primary keys live in us-east-1 (launch region, pending ADR 0001). The replicas exist so that the backups copied to us-east-2 stay decryptable if us-east-1 is lost. Rotation is set on the primary key and KMS copies it to the replicas.
- The `enclave` key is created with no cryptographic grant. It allows `kms:GenerateDataKey` and `kms:Decrypt` only after the production image is built, and only with the image's `PCR0` and `PCR8` as conditions, the pattern proven in ADR 0002. A key with no grant cannot release anything by mistake.
- Secrets use the AWS managed key `aws/secretsmanager`, which costs nothing and AWS rotates every year. CloudWatch Logs uses its default server-side encryption (AES-256-GCM at rest), with no KMS key; associating a KMS key with a log group is optional.
- Secrets Manager holds the third-party credentials: 5 secrets per stack (the Temporal API key and codec key, the WhatsApp system user token and app secret, and the Grafana tokens) plus the Temporal rotator's key in the bootstrap configuration, 6 per account. At launch the API, the worker, the Collector and the enclave's parent run on one server and share its instance role (ADR 0011), so the isolation boundary for secrets is the host: the role may read only the secrets that host needs, and every service on it can read all of them. Each service re-reads its secrets at least every hour, so a rotated Temporal API key reaches it while the previous key is still valid. At most two valid Temporal API keys are stored, plus at most one unrecorded key per crashed rotation that expires on its own within 75 days (ADR 0005). The key of the Temporal rotator (ADR 0005) is a separate secret in the bootstrap configuration, read only by the rotation function; the instance role is never granted it.
- RDS manages the master user password in Secrets Manager and rotates it every 7 days by default. The API and the workers do not use that password: they sign in with IAM database authentication over TLS, proven in ADR 0003.
- Staging has its own `db`, `objects`, `keystore` and `enclave` keys, without replicas, created with each staging session and scheduled for deletion when it ends, so a staging image never uses a production key.

The smoke test of ADR 0002 created the `enclave` key with rotation enabled and verified the attestation binding. The `db`, `objects` and `keystore` keys and their replicas were not created by a smoke test.

### Consequences

- Good, because KMS enforces the attestation binding of the `enclave` key, and KMS API calls are logged in CloudTrail.
- Good, because the multi-Region replicas keep the cross-region backups decryptable without exporting key material.
- Good, because the API and the workers hold no database password: they use IAM authentication tokens, which live 15 minutes.
- Good, because the Temporal rotation function holds a Namespace Admin key, not the Temporal account admin key, so a compromise of an AWS account does not yield Temporal account admin.
- Bad, because IAM database authentication needs between 300 and 1,000 MiB of extra memory on the database instance, according to AWS. A `db.t4g.micro` has 1 GiB, so memory on the database is watched from the first day; the smoke test of ADR 0003 connected with IAM on that class but did not measure the memory.
- Bad, because the key administrator role can still change a key policy, including the `enclave` key's. ADR 0002 records that residual trust point; the product does not claim that operators cannot see user data.
- Bad, because secrets use an AWS managed key, whose policy Sereno cannot change, and log encryption is managed by CloudWatch Logs without a KMS key, so neither has a key policy or KMS audit trail of Sereno's own.
- Bad, because every service on the launch server can read every secret the instance role allows; a compromise of one service exposes the secrets of all of them.
- Bad, because the branch-key store table in DynamoDB and the rotated key versions are not in the cost model yet.

### Confirmation

`infra/smoke/terraform/tests/enclave_key.tftest.hcl` asserts the enclave key pattern: `kms:GenerateDataKey` and `kms:Decrypt` only for the host role and only with both PCR conditions, no statement for the account root or for everyone, an administrator statement without cryptographic operations, and rotation enabled. The live checks of ADR 0002 showed `AccessDenied` for a modified image, a debug-mode image and the parent instance. The production keys get the same test when their module is written.

## Cost

Keys and secrets per scenario, lean profile, us-east-1, USD per month (cost model of 2026-11-17). The KMS line is 7 keys (4 primary keys and 3 replicas) at USD 1 each plus requests; the Secrets Manager line is 4 secrets at USD 0.40 each plus API calls. Prod holds 6, so its 2 extra secrets, USD 0.80 a month, are not modelled; nor are staging's 6 secrets, at most USD 2.40 a month. The staging keys are counted with staging.

| Users | KMS (prod) | Secrets Manager | Staging keys | Total |
| ----- | ---------: | --------------: | -----------: | ----: |
| 0     |       7.00 |            2.10 |         2.00 | 11.10 |
| 1,000 |       7.30 |            2.10 |         2.00 | 11.40 |
| 5,000 |       8.50 |            2.10 |         2.00 | 12.60 |

The staging column is the cost model's 2 keys for a full month. Staging actually creates 4 keys per session and KMS bills a key by the hour only until it is scheduled for deletion, so at most 40 staging hours a month cost about USD 0.22; the column is an upper bound.

Alternatives: Parameter Store, HashiCorp Vault and CloudHSM are not in the cost model. Neither Parameter Store nor Vault is a replacement for the KMS attestation binding of ADR 0002, so either would replace only Secrets Manager. Vault would also be one more service to run, unseal and back up. CloudHSM would need a KMS custom key store, and KMS does not rotate keys in a custom key store automatically.

## Upgrade Triggers

- None: no scale-driven upgrade; revisit on the first contract or audit that requires customer-managed keys for logs and secrets.
- Give each service its own role and secrets when services move to separate hosts or ECS task roles, at the latest with the second server at 8,343 users (ADR 0011).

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
