---
status: accepted
date: 2026-11-17
---

# Launch topology: one server in one zone, public subnet with only 443 open

## Context and Problem Statement

ADRs 0003 to 0010 choose the pieces: a Graviton host, RDS for PostgreSQL, Temporal Cloud, S3, KMS, Vercel, Grafana and Sentry, the WhatsApp Cloud API. This decision fixes how they are laid out in AWS at launch: how many servers and zones, what the network exposes, how TLS, DNS and administrative access work, and which environments exist. The launch has few or no paying users, so the topology must keep the non-negotiable protections (per-user encryption, row-level security, encryption at rest, PITR, TLS everywhere) at the lowest fixed cost, and say exactly when each saving stops being acceptable. The region is us-east-1 (ADR 0001).

## Considered Options

- Launch topology: one server in one zone, public subnet, no NAT or load balancer
- Enterprise topology: ECS on Fargate across 3 zones, a NAT gateway per zone, an Application Load Balancer, interface endpoints and Temporal PrivateLink
- The launch topology on an `m7g.large` with a Nitro Enclave (ADR 0002), the choice until 2026-12-27

## Decision Outcome

Chosen option: the launch topology, because it keeps every non-negotiable protection and costs USD 88.84 a month with no users, against USD 1,124.20 for the enterprise topology, and its limits are written down with the user counts and dates at which each one is lifted.

Compute and network:

- One availability zone and one `t4g.small` server (2 vCPU, 2 GiB, Graviton) in unlimited CPU mode. The API, the Temporal worker and the OpenTelemetry Collector run on it as `systemd` services, each with a memory limit; during a deploy two APIs and two workers overlap within it.
- The server sits in a public subnet with an Elastic IP. Its security group admits only TCP 443. There is no SSH: administration goes through AWS Systems Manager Session Manager. The instance requires IMDSv2.
- Caddy terminates TLS on the server with certificates from Let's Encrypt, obtained through the TLS-ALPN-01 challenge, which validates on port 443 and needs no port 80.
- There is no NAT gateway, no load balancer and no interface endpoint. The server reaches KMS, Secrets Manager, Temporal Cloud, Grafana, Sentry and Meta over their public endpoints with TLS, and S3 through the free gateway endpoint (ADR 0007). RDS sits in private subnets and admits 5432 only from the server's security group (ADR 0003).
- GuardDuty is on in the production account with its basic sources (CloudTrail management events, VPC flow logs and DNS logs) plus S3 protection, RDS protection and EC2 Runtime Monitoring with GuardDuty-managed agent installation through Systems Manager, which the server already uses. EKS audit logs, EBS malware protection and Lambda network logs are switched off explicitly. A multi-region CloudTrail trail of management events delivers to an audit bucket with 365-day retention, and IAM Access Analyzer runs at account scope. None of these exist in staging.

DNS:

- `sereno.finance` is served by Cloudflare DNS (name servers `demi.ns.cloudflare.com` and `javier.ns.cloudflare.com`). API records are DNS-only, not proxied, so Cloudflare does not see or terminate the API's traffic, and clients reach the server's own IP.
- DNSSEC: Cloudflare signs the zone, and its `DS` record was published at the registrar on 2026-11-17, which completes the chain of trust. On 2026-11-18 the `.finance` registry returned the `DS` record for `sereno.finance` (key tag 2371, algorithm 13, digest type 2) and a validating resolver (1.1.1.1) set the `ad` flag for the zone.
- CAA records limit issuance to Let's Encrypt and the certificate authorities Vercel uses. On 2026-11-17 the zone had no CAA record yet; they are added with the server's first certificate.

Accounts and environments:

- AWS Organizations with three accounts: `management` (billing and the organization only), `prod` and `staging`.
- Staging is created on demand by Terraform for a test session and destroyed after it, within a budget of 40 hours a month. Development runs locally. Vercel preview deployments have no backend of their own.

A single zone cannot promise 99.9 % availability. AWS commits to 99.5 % for a single EC2 instance; its 99.99 % region-level commitment needs instances in two or more zones. The internal SLO for the API is 99.5 % until a second zone exists, and no public text promises more.

Measured on a staging `t4g.small` on 2026-12-27 (1,840 MiB usable), with two APIs, two workers, the Collector and Caddy running, as during a deploy:

| Measure                                            | Result                                    |
| -------------------------------------------------- | ----------------------------------------- |
| Host memory in use, idle / under load              | 277 MiB / 369 MiB                         |
| Load: 30,000 readiness checks, 300 at a time       | 8 s, all answered 200                     |
| Peak of each API / each worker / Collector / Caddy | 16 MiB / 9 MiB / 119 MiB / 16 MiB         |
| SSM agent, peak                                    | 247 MiB, file cache included              |
| Hourly exchange-rate workflow on the worker        | completed in 1 s against the real sources |

The services do not process documents yet, so these figures do not cover that work.

### Consequences

- Good, because the fixed bill is about a thirteenth of the enterprise topology's, and every protection that guards user data is kept.
- Good, because there is one machine to patch and observe, and its exposure is one TCP port behind TLS.
- Good, because each limit has a trigger with a user count or a date, so the upgrades are planned, not discovered.
- Bad, because the zone and the server are single points of failure: if either fails, Sereno is down. RDS recovers by PITR with up to 5 minutes of data lost and an hour or more to restore, and recovery in another region takes hours.
- Bad, because the API and the worker share 2 GiB, and a `t4g.small` earns CPU credits for 20 % of each vCPU: a longer average above that is billed, and heavy document work must be measured before it runs there.
- Bad, because the server that serves a document can read it: nothing attests what runs there, and no public text may say otherwise.
- Bad, because all services share the server's instance role, so the isolation boundary for secrets and AWS permissions is the host, not the service (ADR 0006).
- Bad, because there is no load balancer: no WAF in front of the API, and the server holds its own TLS private key.
- Bad, because the server's outbound traffic to AWS services and third parties crosses the public internet, protected by TLS but not by a private network.
- Bad, because the GuardDuty bill is not modelled beyond the foundational USD 6.20 a month: EC2 Runtime Monitoring is published at USD 1.50 per monitored vCPU a month for the first 500 vCPUs, about USD 3.00 for the 2 vCPUs of the server, and S3 protection at USD 0.80 per million S3 data events for the first 500 million a month. The published rate for RDS protection login events was not read. These are estimates from published rates, not modelled, and expected to be small at launch volumes.
- Bad, because the Runtime Monitoring agent's connectivity is not confirmed until the first apply: with automated agent management GuardDuty connects new enablements over a link-local address or a GuardDuty-managed `guardduty-data` endpoint, at no extra charge, and the host's security group admits outbound 443 only. The agent's coverage status must read healthy after the first deploy (accessed 2026-11-17, see More Information).

### Confirmation

`infra/smoke/terraform/tests/network.tftest.hcl` asserts that the only VPC endpoint is the S3 gateway endpoint, that no route goes through a NAT gateway, that the database subnets have no internet route, that the host's security group has no ingress, that IMDSv2 is required with a hop limit of 1, and that no SSH key pair exists. The production module adds port 443, the Elastic IP and Caddy, with tests of its own. DNSSEC is confirmed when `dig +short DS sereno.finance` returns the record Cloudflare shows and a validating resolver sets the `ad` flag for the zone.

## Cost

Whole infrastructure bill per scenario, USD per month (us-east-1, on-demand list prices; the launch and enclave columns come from cost model runs on 2026-12-27 and 2026-12-26, the enterprise column from the one of 2026-11-17). The launch column includes staging on demand, Vercel, Temporal Cloud, Grafana, Sentry and DNS; WhatsApp and AI providers are not included.

| Users | Launch topology (chosen) | With an `m7g.large` and an enclave | Enterprise topology |
| ----- | -----------------------: | ---------------------------------: | ------------------: |
| 0     |                    88.84 |                             141.43 |            1,124.20 |
| 1,000 |                   131.06 |                             183.65 |            1,182.86 |
| 5,000 |                   426.57 |                             494.42 |            1,417.56 |

Upgrades priced by the cost model, added to the launch column:

| Upgrade                                                       | 100 users | 1,000 users | 5,000 users |
| ------------------------------------------------------------- | --------: | ----------: | ----------: |
| Second zone (Multi-AZ database, second server, load balancer) |     70.64 |       71.53 |      200.81 |
| Private network (NAT gateway, interface endpoints)            |     80.35 |       80.75 |       82.55 |
| Staging always on, instead of 40 hours a month                |     40.81 |       40.81 |       40.81 |

## Upgrade Triggers

- Add a second zone at 360 paying users or before 2027-07-01 (start of the income-tax filing season), whichever comes first. At 360 users it costs USD 70.66 a month, 2 % of revenue at USD 10 per user.
- Add the private network (NAT, interface endpoints, Temporal PrivateLink, a load balancer with WAF) at about 760 paying users, together with the second zone, which brings the load balancer: both together cost USD 151.46 a month at that point.
- Move the server to `t4g.medium` (USD 12.26 a month more) if its memory stays above 75 % for 24 hours.
- Move the server to `m7g.large` at 1,113 users and to `m7g.xlarge` at 6,201 users, when the modelled load passes its sustained CPU.
- Add a second server at 12,560 users.
- The cost model would afford the private network alone at 410 users (USD 80.48 a month, 2 % of revenue), but private subnets need the load balancer that comes with the second-zone layout, so it is bought with the second zone at about 760 users, not alone.
- Never keep staging always on: it would add USD 40.81 a month for an environment used 40 hours.

## More Information

- EC2 SLA: 99.5 % per instance, 99.99 % per region with instances in two or more zones: https://aws.amazon.com/compute/sla/ (accessed 2026-11-17)
- Let's Encrypt challenge types, TLS-ALPN-01 on port 443: https://letsencrypt.org/docs/challenge-types/ (accessed 2026-11-17)
- Caddy automatic HTTPS and its ACME challenges: https://caddyserver.com/docs/automatic-https (accessed 2026-11-17)
- Session Manager: https://docs.aws.amazon.com/systems-manager/latest/userguide/session-manager.html (accessed 2026-11-17)
- IMDSv2: https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/configuring-instance-metadata-service.html (accessed 2026-11-17)
- Cloudflare DNS-only records: https://developers.cloudflare.com/dns/proxy-status/ (accessed 2026-11-17)
- Cloudflare DNSSEC, `DS` record added at the registrar: https://developers.cloudflare.com/dns/dnssec/ (accessed 2026-11-17)
- Cloudflare CAA records: https://developers.cloudflare.com/ssl/edge-certificates/caa-records/ (accessed 2026-11-17)
- GuardDuty: https://docs.aws.amazon.com/guardduty/latest/ug/what-is-guardduty.html (accessed 2026-11-17)
- GuardDuty Runtime Monitoring agent connectivity, link-local or `guardduty-data` endpoint, no extra cost: https://docs.aws.amazon.com/guardduty/latest/ug/runtime-monitoring-agent-connectivity.html (accessed 2026-11-17)
- GuardDuty automated agent management for EC2, through Systems Manager: https://docs.aws.amazon.com/guardduty/latest/ug/how-runtime-monitoring-works-ec2.html (accessed 2026-11-17)
- GuardDuty pricing: https://aws.amazon.com/guardduty/pricing/ (accessed 2026-11-17)
