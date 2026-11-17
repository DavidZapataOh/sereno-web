---
status: accepted
date: 2026-11-17
---

# Object storage: Amazon S3 with SSE-KMS, bucket keys and per-user encryption in the application

## Context and Problem Statement

Users upload financial documents: bank and exchange statements, tax certificates, receipts. They must be stored encrypted, never be public, survive deletion by mistake, and be readable only by the services that process them, with raw documents decrypted only inside the enclave (ADR 0002). The server that reads and writes them runs in us-east-1 (launch region, pending ADR 0001) without a NAT gateway. Where are the documents stored, and how are they encrypted?

## Considered Options

- Amazon S3 in the launch region
- Cloudflare R2

## Decision Outcome

Chosen option: Amazon S3, because it encrypts with Sereno's own KMS key, it is reached from the server through a gateway endpoint that costs nothing, it replicates to the recovery region with the same key family, and at the launch scenarios it costs at most USD 1.70 a month more than R2.

Settings:

- Server-side encryption with the `objects` KMS key (ADR 0006) and S3 Bucket Keys enabled, which AWS says cut KMS request costs by up to 99 %.
- Versioning on, and S3 Block Public Access on at the bucket and the account.
- The server reaches S3 through a gateway VPC endpoint. AWS charges nothing for gateway endpoints, and S3 traffic does not need a NAT gateway.
- Every document is also encrypted by the application with a per-user key from the hierarchical keyring before it is uploaded. S3 encryption protects the storage; the per-user key decides who can read a document. The design intent is that neither a copy of the bucket nor the `objects` key alone reveals a document; no test has proven it yet.
- Documents are replicated to us-east-2, where the `objects` key has its multi-Region replica.

Because the application encrypts before upload, the storage provider holds only ciphertext. Moving to another provider later is a copy of opaque objects, with no re-encryption.

The smoke network (`infra/smoke/terraform/network.tf`) creates the S3 gateway endpoint and a bucket. The document bucket's settings above were not created by a smoke test.

### Consequences

- Good, because S3 stays inside the same AWS account, IAM roles, CloudTrail and KMS key policies as the rest of the stack.
- Good, because the gateway endpoint keeps S3 traffic off the NAT path at no charge.
- Good, because the per-user application encryption makes the storage choice reversible.
- Bad, because S3 charges for storage and requests that R2 does not, about USD 1.70 a month at 5,000 users in the cost model.
- Bad, because versioning keeps every overwritten or deleted version, so deletion on a user's request must delete all versions, and lifecycle rules must expire old ones.

### Confirmation

The smoke network test (`infra/smoke/terraform/tests/network.tftest.hcl`) covers the gateway endpoint. The document bucket's encryption, bucket key, versioning, public access block and replication get their own Terraform test when the bucket module is written.

## Cost

Document storage per scenario, lean profile, us-east-1, USD per month (cost model of 2026-11-17). The R2 column adds the AWS data transfer out that uploading new documents from the server to R2 would cost.

| Users | S3 (chosen) | Cloudflare R2 | R2 saves |
| ----- | ----------: | ------------: | -------: |
| 0     |        0.14 |          0.00 |     0.14 |
| 1,000 |        3.14 |          2.64 |     0.50 |
| 5,000 |       15.14 |         13.44 |     1.70 |

The replica in us-east-2 is not in these figures: the cost model counts it in its cross-region backup line together with the database backup copies.

## Upgrade Triggers

- Move to R2 if the cost model or the bill shows it saving more than USD 20 a month over S3. At 5,000 users it saves USD 1.70.

## More Information

- S3 Bucket Keys reduce KMS request costs by up to 99 %: https://docs.aws.amazon.com/AmazonS3/latest/userguide/bucket-key.html (accessed 2026-11-17)
- Gateway endpoints for S3 have no additional charge: https://docs.aws.amazon.com/vpc/latest/privatelink/gateway-endpoints.html (accessed 2026-11-17)
- S3 Block Public Access: https://docs.aws.amazon.com/AmazonS3/latest/userguide/access-control-block-public-access.html (accessed 2026-11-17)
- S3 Versioning: https://docs.aws.amazon.com/AmazonS3/latest/userguide/Versioning.html (accessed 2026-11-17)
- R2 pricing, no egress fees: https://developers.cloudflare.com/r2/pricing/ (accessed 2026-11-17)
- S3 prices, us-east-1: https://pricing.us-east-1.amazonaws.com/offers/v1.0/aws/AmazonS3/current/us-east-1/index.json (accessed 2026-11-17)
