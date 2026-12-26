---
status: accepted
date: 2026-11-17
---

# Workflow engine: Temporal Cloud over its public endpoint with API keys, workers in Rust

## Context and Problem Statement

Sereno runs long, retryable jobs: importing bank and exchange statements, reconciling movements, preparing tax drafts and sending reminders. They must survive restarts and deploys, retry with backoff, and keep a history that can be audited. The inputs and results of those jobs are a user's financial data, so the engine must never see them in clear. The workers run in Rust, the language of the rest of the backend, on the same host as the confidential compute. Which workflow engine, connected how, and with which worker SDK, meets that at launch?

## Considered Options

- Temporal Cloud, pay-as-you-go, over the public endpoint with TLS and API keys
- Temporal Cloud with AWS PrivateLink
- Self-hosted Temporal on Sereno's own AWS account
- Workers in TypeScript or Go instead of Rust

## Decision Outcome

Chosen option: Temporal Cloud on the pay-as-you-go plan, reached over its public gRPC endpoint with TLS and an API key that belongs to a service account, with workers written in Rust on `temporalio-sdk` 1.1.1 and every payload and failure detail encrypted by the worker before it leaves the host. It is the cheapest option at launch that needs no engine to operate, and Temporal Cloud stores payloads and failure details only as ciphertext.

Production settings:

- One namespace per environment, `sereno-prod` and `sereno-staging`, each created in `aws-us-east-1` with API key authentication and no mTLS. Prod keeps 30 days of history and is protected against deletion; staging keeps 1 day. The staging namespace persists between staging sessions, so its service accounts and the rotator's key are created once.
- Every API key belongs to a service account, never to a person. The workers and the API use a namespace-scoped service account with Write permission on their own namespace and only the implicit Read account role that Temporal gives every namespace-scoped service account. Its key lives in AWS Secrets Manager and a rotation function replaces it every 30 days with a key that expires after 75 days. A rotation keeps the old key valid for one more cycle, until the workers run on the new one, and revokes the key before it, so a key is revoked 60 days after it is created and 15 days remain for a failed rotation to be retried. Temporal sends expiry notices 30, 20 and 10 days ahead, so the 30- and 20-day notices also arrive for the key that is about to be revoked; only a 10-day notice means a rotation is late.
- At most two valid keys of the workers' account are stored in Secrets Manager (`AWSCURRENT` and `AWSPREVIOUS`), plus at most one unrecorded key per crashed rotation that expires on its own within 75 days. The rotator cannot list the keys of another service account (Temporal answers 403 "only global admins or namespace admins may list API keys for other users" to a namespace-scoped Namespace Admin), so the rotation function finds keys only by the ids stored in the secret: each rotation deletes the keys stored in versions that are neither `AWSCURRENT` nor `AWSPREVIOUS`, such as a rotation abandoned after its key was stored. A key created in Temporal whose function stops before storing it has no recorded id; nothing deletes it and it lives until its expiry. Taking staging down revokes every key stored in its secret before the secret is destroyed.
- The rotation function signs in as a second namespace-scoped service account, with Namespace Admin permission on the same namespace: Temporal lets a Namespace Admin create, read and delete by id the API keys of the namespace-scoped service accounts it administers, but not list them. An operator creates that account's key once, with the account admin key, and stores it in the bootstrap configuration as `sereno/<stack>/temporal/rotator-api-key`. The server is never granted it. The account admin key is used only by Terraform, from the founder's machine or CI, and is stored in no AWS account.
- The payload codec encrypts every payload with AES-256-GCM before it is sent and decrypts it on the worker, so Temporal Cloud stores only `binary/encrypted` payloads. The codec key lives in AWS Secrets Manager, next to the API key.
- `temporalio-sdk`, `temporalio-client`, `temporalio-common`, `temporalio-macros` and `temporalio-workflow` are pinned at `=1.1.1` (published 2026-10-30). Version 1.2.0 was published on 2026-11-09 and was not yet 14 days old. The Terraform provider `temporalio/temporalcloud` is pinned at `1.10.0` (published 2026-11-03).

Smoke test on the launch path (us-east-1, 2026-11-17). Terraform created the namespace `sereno-smoke` in `aws-us-east-1` with API key authentication and 1-day retention. The worker and the client are static `aarch64-unknown-linux-musl` binaries. They ran on the m7g.large host, which reaches the internet from a public subnet, with no NAT and no PrivateLink. Both read the API key and the codec key from Secrets Manager through the host's instance role.

| Check                                     | Result                                                                                                                                                                                                                                                                                                                         |
| ----------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Region catalogue                          | the provider's `temporalcloud_regions` listed both `aws-us-east-1` and `aws-sa-east-1`. A Terraform postcondition requires both before anything is created                                                                                                                                                                     |
| Namespace endpoint                        | the namespace returned the regional API key endpoint `us-east-1.aws.api.temporal.io:7233`                                                                                                                                                                                                                                      |
| TLS to the public endpoint, from the host | `openssl s_client -brief`: TLSv1.3, `TLS_AES_256_GCM_SHA384`, `Verification: OK` against the host's system roots                                                                                                                                                                                                               |
| Before the namespace existed              | the client read both secrets, connected over TLS and was refused with `PermissionDenied` ("Request unauthorized"), exit 1                                                                                                                                                                                                      |
| Workflow end to end                       | `start --message ping` returned `{"result":{"echoed":"echo: ping"}}` while the worker polled the `smoke` task queue on the host                                                                                                                                                                                                |
| What Temporal Cloud stores                | `temporal workflow show --output json`, run without the codec, listed 4 payloads: the workflow input, the activity input, the activity result and the workflow result. Each had `encoding` = `binary/encrypted` and `encryption-key-id` = `smoke/temporal-codec-key`. None of them decoded to text containing `ping` or `echo` |
| Teardown                                  | the namespace, the secrets (no recovery window) and the host were destroyed in the same session. The Cloud Ops API then listed no namespaces                                                                                                                                                                                   |

The live run had no failures, and its build did not yet encode failure details. Failure encoding was verified against the dev server only (see Confirmation); the codec runs in the worker, before anything is sent. The worker only sends an API key over TLS: it refuses an API key with a non-`https` address. The Temporal Cloud web UI was not checked in this test.

### Consequences

- Good, because there is no engine to run, patch or back up, and the bill starts at USD 2.75 a month.
- Good, because Temporal Cloud stores payloads and failure details only as ciphertext. The codec key is kept in Sereno's AWS account and never sent to Temporal, so a person with access to the namespace sees every payload, and every failure message and stack trace, as `binary/encrypted`.
- Good, because the worker shares its language, its crates and its musl build with the rest of the backend and the enclave code.
- Good, because no credential on the server or in the rotation function reaches beyond its namespace: a leaked worker key can run workflows in one namespace, and a leaked rotator key can manage the API keys of that namespace's service accounts. Neither has an account role above the implicit Read role of every namespace-scoped service account, and neither can be reassigned to another namespace.
- Bad, because workflow traffic crosses the public internet. It is protected by TLS 1.3 and the API key, but not by a private network.
- Bad, because the API key is a bearer credential that expires. A missed rotation stops the workers.
- Bad, because a rotation that crashes between creating a key and storing it leaves a valid key no one holds, for up to 75 days, and Temporal allows 20 unexpired keys per service account. Listing and deleting such keys needs a credential with an account role above Namespace Admin, which this design keeps out of AWS.
- Bad, because the rotator's own key is rotated by hand before it expires, at most 2 years after it is created, and the account admin key is a GitHub secret for CI applies, so a compromise of CI yields Temporal account admin.
- Bad, because the codec key id is written in clear into every payload's metadata. It is therefore a secret name, never an ARN (the worker rejects an ARN), so the AWS account ID stays out of the history.
- Bad, because the Rust SDK takes the API key as a plain `String`, so the copy inside the SDK is not zeroized when it is dropped. The worker's own copies are.
- Bad, because the Rust SDK has no encryption example. The codec follows the SDK's `PayloadCodec` trait and the wire format of Temporal's encryption samples in the other SDKs (protobuf-serialized payload, `binary/encrypted`, `encryption-key-id`).
- Bad, because some metadata stays in clear in the history: workflow ids, workflow and activity type names, task queue names, worker identities (`pid@host`), search attributes, and the placeholder message `Encoded failure` that replaces each failure message.

### Confirmation

`infra/smoke/terraform/tests/temporal.tftest.hcl` asserts the namespace (region, API keys, no mTLS CA, 1-day retention), that exactly the two secrets are declared and are deleted without a recovery window, that the host role may read only those two secrets, and that the namespace cannot be enabled without the host. The region postcondition in `infra/smoke/terraform/temporal.tf` runs against the real catalogue on every apply. `infra/smoke/temporal/tests/dev_server.rs` runs the same workflow against `temporal server start-dev` and asserts that all 4 payloads are encrypted. A second test there runs a workflow whose activity fails with a message standing in for private data. It asserts that both failure events carry `binary/encrypted` encoded attributes and that no history event contains the message.

`infra/modules/temporal/tests/temporal.tftest.hcl` asserts the namespace settings for each environment (region, API keys, retention, delete protection) and that both service accounts set no `account_access` and no `namespace_accesses`, and set `namespace_scoped_access` to this namespace with `write` for the workers and `admin` for the rotator. The implicit Read account role is added by Temporal and is not visible to the test.

No secret value enters the Terraform state, because the configuration declares the secrets without a version and their values are put with the CLI. The live check confirmed it: the state taken while both secrets held values listed only their metadata, with no `secret_string` and no part of the API key.

## Cost

Temporal Cloud per scenario, lean profile, pay-as-you-go with 10 % support, from the cost model of 2026-11-17. At 5,000 users it is the largest single line of the infrastructure bill.

| Users | Actions per month | Monthly cost (USD) |
| ----- | ----------------: | -----------------: |
| 0     |            50,000 |               2.75 |
| 1,000 |           450,000 |              27.11 |
| 5,000 |         2,050,000 |             124.55 |

The staging namespace adds USD 1.10 a month at every scenario. PrivateLink and a self-hosted Temporal are not in the cost model, so their cost is not compared here. A self-hosted Temporal would also need its own database, upgrades and on-call.

## Upgrade Triggers

- Add Temporal PrivateLink when the private network ships, which the cost model affords together with a second zone at 1,010 paying users. Before that, confirm with Temporal whether PrivateLink requires a plan other than pay-as-you-go.
- Re-evaluate a self-hosted Temporal when the Temporal Cloud line exceeds USD 500 a month for 3 consecutive months. The cost model reaches it at about 21,200 users, or 8.5 million actions a month at 400 actions per user plus 50,000 fixed.
- Move to `temporalio-sdk` 1.2.x once it has been published for 14 days and passes the smoke workflow on the dev server.

## More Information

- Smoke sources: `infra/smoke/terraform/temporal.tf`, `infra/smoke/temporal/`. Environment module: `infra/modules/temporal/`.
- API keys, expiry notices and rotation: https://docs.temporal.io/cloud/api-keys (accessed 2026-11-17)
- Service accounts, and namespace-scoped service accounts with their implicit Read account role: https://docs.temporal.io/cloud/manage-access/service-accounts (accessed 2026-11-17)
- Rust client with an API key and TLS: https://docs.temporal.io/develop/rust/client/temporal-client (accessed 2026-11-17)
- Payload codecs and encryption: https://docs.temporal.io/production-deployment/data-encryption (accessed 2026-11-17)
- Wire format of Temporal's encryption sample: https://github.com/temporalio/samples-go/tree/main/encryption (accessed 2026-11-17)
- Regions: https://docs.temporal.io/cloud/regions (accessed 2026-11-17)
- PrivateLink: https://docs.temporal.io/cloud/connectivity (accessed 2026-11-17)
- Pay-as-you-go pricing: https://temporal.io/pricing (accessed 2026-11-17)
- Terraform provider: https://registry.terraform.io/providers/temporalio/temporalcloud/1.10.0/docs (accessed 2026-11-17)
