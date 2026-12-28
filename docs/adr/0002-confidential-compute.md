---
status: superseded
date: 2026-11-17
---

# Confidential compute: Nitro Enclaves on a Graviton m7g.large

Superseded on 2026-12-27 by [ADR 0011](0011-launch-topology.md). The launch runs no enclave: it doubled the server's bill and more, and the product makes no public claim that depends on it. Data stays encrypted with a key per person (ADR 0006). The smoke test below was removed from the repository after commit `5734c6d`; its results stay here in case attested processing is bought later.

## Context and Problem Statement

Raw financial documents must be decrypted only by code whose measurement matches a published, reproducible build. The data key that decrypts them must reach only that code. Where does that code run, on what machine, and how is the key bound to it? This decision covers the decryption step alone: it does not by itself keep Sereno's operators from seeing user data, because the key administrator can still change the key policy and the API and workers do not run attested yet.

## Considered Options

- AWS Nitro Enclaves on EC2 Graviton `m7g.large`, data key bound to PCR0 and PCR8 in the KMS key policy
- EC2 confidential VM with AMD SEV-SNP (`m6a`, `c6a`, `r6a`)
- Confidential GPU VM (NVIDIA H100 with a CPU TEE) on another cloud

## Decision Outcome

Chosen option: Nitro Enclaves on `m7g.large`, because it is the only option that runs in the launch region next to the rest of the stack, costs one small server, and lets KMS itself refuse the key to anything but the measured image.

- `m7g.large` (2 vCPU, 8 GiB) is the smallest Graviton size that supports Nitro Enclaves. The allocator gives the enclave 1 vCPU and 4 GiB; the parent keeps 1 vCPU and the rest of the memory.
- The KMS key policy allows `kms:GenerateDataKey` and `kms:Decrypt` to the host role only with `kms:RecipientAttestation:PCR0` (SHA-384 of the enclave image) and `kms:RecipientAttestation:PCR8` (SHA-384 of the image signing certificate). No statement names the account root.
- The enclave image is built reproducibly: base image by digest, Debian packages from a dated snapshot, crates from `Cargo.lock`, fixed timestamps and paths. Its PCR values are published with each build. Two clean builds on the same Nitro parent gave the same PCR0 (`verify-reproducible.sh`); a rebuild on a second machine has not been tested yet (see Upgrade Triggers).

Founder decision: first prove that vision and voice models reach the required quality on CPU inside Nitro. If they do not, that processing moves to a confidential GPU in a US region, under a transmission contract and a privacy notice that says so.

Smoke test on the launch shape (enclave 1 vCPU / 4096 MiB, us-east-1, 2026-11-17):

| Check                           | Command                                                            | Result                                                                                                                                                                 |
| ------------------------------- | ------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Launch enclave shape            | `nitro-cli describe-enclaves`, `nproc`, `free -m`                  | Enclave `RUNNING` with 1 vCPU and 4096 MiB; parent keeps 1 vCPU and 3,666 MiB (3,064 MiB available with the enclave up)                                                |
| Release with the genuine PCRs   | `host serve --expect key-released` + `run-enclave out/genuine.eif` | `KeyReleased`, KMS request ID present, `GenerateDataKey` in 32 ms                                                                                                      |
| Modified image (one extra file) | `host serve --expect access-denied` + `out/tampered.eif`           | `AccessDenied`                                                                                                                                                         |
| Debug mode (PCRs all zero)      | same, `out/genuine.eif --debug-mode`                               | `AccessDenied`                                                                                                                                                         |
| Parent without attestation      | `host direct`                                                      | `AccessDeniedException`                                                                                                                                                |
| Overhead                        | `host bench --records 10000` against the enclave's bench           | Median of 30 passes over 10,000 AES-256-GCM records of 256 bytes: 1.508 ms in the enclave, 1.493 ms on the parent, `overhead_pct` = 0.96 % (p95 1.523 ms and 1.598 ms) |

The measured overhead (about 1 %) is below the 4-8 % the literature reports for confidential H100 GPUs and the under-10 % it reports for CPU TEEs, because this bench is pure in-memory CPU work. The real cost of the boundary is the KMS round trip through vsock (about 30 ms per data key), paid once per key, not per record.

Published measurements of this build (SHA-384, hex). PCR8 belongs to the smoke test's throwaway signing certificate; a release signs with its own certificate and publishes its PCR8 alongside:

- PCR0 `d80f4e5a3967aaa86065c18e0fbc830ae601ca6c5dcb4a05e6fc3eedf0c536a42e1b782014641d8981b38266f3759683`
- PCR1 `3b4a7e1b5f13c5a1000b3ed32ef8995ee13e9876329f9bc72650b918329ef9cf4e2e4d1e1e37375dab0ba56ba0974d03`
- PCR2 `b808cb4a29d010606ee5641c8c4b112a3dd311ff30a36c0ad46344172df22e5b69c78581fba7f8cf7c3c6f587f604d6a`
- PCR8 `28ae1c2f4ead105afbfb6955810d2b46d893c3a0ba07039231c4dfcdb81867c5b314eac914d0122c2514e68ae56aa630`
- Tampered image PCR0 `81219ec9b7a376384cea0918818fa5fdcd65d1a15f0383619adc6e8089d0feba669006544d75bfd526cc4b41394390fd`

### Consequences

- Good, because KMS enforces the binding: a modified image, an image in debug mode or the parent instance itself get `AccessDenied`, as measured above.
- Good, because one `m7g.large` carries the API, the worker and the enclave at launch.
- Good, because two clean rebuilds of the same commit on the same host reproduced PCR0, the precondition for checking the published value independently.
- Bad, because the enclave has no GPU: vision and voice models must fit on 1 vCPU and 4 GiB, or the server grows, or that step leaves AWS.
- Bad, because every enclave release changes PCR0 and needs a key policy update in the same deployment.
- Bad, because the key administrator (`OrganizationAccountAccessRole` in the account that holds the key, which keeps `kms:PutKeyPolicy`) can rewrite the PCR conditions and then obtain the key, and nothing alerts on that today. Planned mitigation, not built yet: a CloudTrail alert on `PutKeyPolicy` for this key and a policy lockout in a later hardening step. Until those exist and the API and workers also run attested, the product does not claim that operators cannot see user data.

### Confirmation

`infra/smoke/enclave-kms/verify-reproducible.sh` rebuilds the genuine image twice from scratch and a tampered one, and fails unless PCR0 is stable and the tampered PCR0 differs. The live checks in the table run `host serve` with `--expect key-released` or `--expect access-denied`, and `host direct`, each exiting 0 only on the expected outcome. Reproducibility is confirmed on one host only; the cross-machine check in Upgrade Triggers is pending.

## Cost

Host server per scenario, lean profile, us-east-1, on-demand (cost model of 2026-11-17):

| Users | Server         | Monthly cost (USD) |
| ----- | -------------- | -----------------: |
| 0     | 1 × m7g.large  |              62.77 |
| 1,000 | 1 × m7g.large  |              62.77 |
| 5,000 | 1 × m7g.xlarge |             122.34 |

The figures include the server's EBS volume. Alternatives priced the same way: EC2 SEV-SNP is not offered in us-east-1, and a confidential H100 VM is a whole-GPU machine billed by the hour.

## Upgrade Triggers

- Move the host to `r7g.large` (+USD 18.6 per month: USD 0.1071 against 0.0816 per hour) if a vision or voice model does not fit in the enclave's 4 GiB.
- Move to `m7g.xlarge` at 4,172 users.
- Add a second server at 8,343 users.
- Before the first production enclave release, and no later than 2027-03, rebuild the published commit on a second machine (not the parent that built it) and require the same PCR0; if it differs, remove the non-deterministic input before publishing any PCR.

## More Information

Confidential GPU offers in US regions, from each cloud's official documentation:

- AWS: no confidential GPU. Nitro Enclaves get only vCPUs and memory from the parent, and EC2 SEV-SNP runs only on `m6a`, `c6a` and `r6a` in US East (Ohio) and Europe (Ireland). https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/sev-snp.html (accessed 2026-11-17)
- Azure: NCCads H100 v5 (AMD SEV-SNP with an NVIDIA H100 NVL) in East US 2. https://learn.microsoft.com/en-us/azure/confidential-computing/gpu-options (accessed 2026-11-17), https://techcommunity.microsoft.com/blog/azureconfidentialcomputingblog/general-availability-azure-confidential-vms-with-nvidia-h100-tensor-core-gpus/4242644 (accessed 2026-11-17)
- Google Cloud: Confidential VM `a3-highgpu-1g` (Intel TDX with an NVIDIA H100) in us-central1-a and us-east5-a. https://docs.cloud.google.com/confidential-computing/confidential-vm/docs/supported-configurations (accessed 2026-11-17)

Sources:

- Nitro Enclaves requirements and supported instances: https://docs.aws.amazon.com/enclaves/latest/user/nitro-enclave.html (accessed 2026-11-17)
- KMS condition keys for Nitro Enclaves: https://docs.aws.amazon.com/kms/latest/developerguide/conditions-nitro-enclave.html (accessed 2026-11-17)
- `nitro-cli build-enclave` and signed images (PCR8): https://docs.aws.amazon.com/enclaves/latest/user/cmd-nitro-build-enclave.html (accessed 2026-11-17)
- Literature overhead: CPU TEEs under 10 % throughput, H100 confidential GPUs 4-8 %: https://arxiv.org/abs/2509.18886 (accessed 2026-11-17)
- EC2 on-demand prices, us-east-1: https://pricing.us-east-1.amazonaws.com/offers/v1.0/aws/AmazonEC2/current/us-east-1/index.json (accessed 2026-11-17)
