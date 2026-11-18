---
status: accepted
date: 2026-11-17
---

# Observability provider: Grafana Cloud Free and Sentry Developer, US regions

## Context and Problem Statement

Sereno needs traces, metrics and logs from the API, the workers and the web, service level objectives with burn-rate alerts, and error reports with stack traces. At launch there is one server and one person on call, and the bill must stay near zero until there are paying users. Sereno is a business, so a free plan qualifies only if its terms allow use by a business. Which providers receive the telemetry, on which plans? How the telemetry is collected and scrubbed is a separate design, not part of this decision.

## Considered Options

- Grafana Cloud Free (traces, metrics, logs, SLOs) and Sentry Developer (errors)
- Grafana Cloud Pro and Sentry Team
- Datadog
- Amazon CloudWatch with AWS X-Ray

## Decision Outcome

Chosen option: Grafana Cloud Free and Sentry Developer, both in a US region, because their terms allow use for a business's internal purposes, their quotas cover the launch scenarios, and they cost nothing.

What the terms say (read on 2026-11-17):

- Grafana Cloud is governed by the Grafana Labs Master Services Agreement (last updated 2025-09-30). It licenses use "solely for Customer's own internal business purposes" and has no clause that limits free use to non-commercial, evaluation or non-production purposes. The pricing page presents the free tier as fit for "early-stage startups". Section 13.15 makes free services "AS IS", lets Grafana Labs end them at any time, and excludes them from uptime commitments and from the security and compliance obligations of Section 4 (protection of customer data and personal data).
- Sentry's Terms of Service allow use "only for its internal business purposes", which includes monitoring an application the customer operates. Service offered on a free basis is a "No-Charge Product" (Section 17): allowed for the period Sentry designates, which the pricing page states as "forever" for the Developer plan, with no warranty, service levels or support, liability capped at USD 50, and terminable by either party at any time.

Both plans therefore allow Sereno's use, with no service levels and, for Grafana Free, no contractual data-protection obligations. That shapes the decision:

- Telemetry sent to either provider must carry no user financial data and no personal data: no names, document numbers, phone numbers, amounts or free text from users. The scrubbing happens before export, in Sereno's own collector and SDK configuration.
- Grafana Cloud receives traces (tail-sampled), metrics and logs, and hosts the SLOs and their alerts. Free includes 10,000 active series, 50 GB of logs and 50 GB of traces a month, 14 days of retention and 3 active users.
- Sentry receives errors only; traces go to Grafana. Developer includes 5,000 errors a month, 30 days of lookback and 1 user.
- Each provider's stack or organization is created in a US data region.
- Terraform creates one Sentry project per service (`api`, `worker`, `web`) for all environments, told apart by the `environment` tag, with one client key each. The provider's `sentry_key` resource stores the public DSN in the Terraform state, and also the deprecated secret part of the DSN (`secret`, `dsn_secret`), which the provider always reads and cannot leave out. This is accepted: Sentry documents the DSN as safe to keep public because it only allows submitting events, never reading them, and calls the secret part optional and effectively deprecated. Mitigation: the state lives in each account's `sereno-tfstate-<account_id>` bucket (created by `infra/bootstrap`), encrypted at rest with SSE-S3, TLS only, and denied by bucket policy to every principal except the founder (directly in the management account, through `OrganizationAccountAccessRole` in member accounts) and the two Terraform CI roles. If the state leaks, each key is replaced (a new `sentry_key`, the old one deleted), which revokes the old DSN.

If a provider ends the free plan, the fallback is the paid plan of the same provider (Grafana Pro, Sentry Team), USD 48 a month together, with no change to the instrumentation.

### Consequences

- Good, because telemetry costs nothing at launch, and moving to the paid plan of the same provider is a billing change, not a new integration.
- Good, because the free quotas cover the modelled log and trace volume with room to spare: at 5,000 users the cost model estimates 5 GB of logs and 3 GB of traces a month, 10 % and 6 % of the quotas.
- Bad, because the cost model's 8,000 active series are 80 % of Grafana Free's 10,000 from the first day, so that quota is the first one to watch.
- Bad, because neither free plan has service levels, and either provider may end it at any time. An alerting outage would go unnoticed unless something outside Grafana checks it.
- Bad, because Grafana Free carries no contractual obligation to protect customer or personal data, so the rule that telemetry carries no personal data is a hard requirement, not a preference.
- Bad, because retention is short: 14 days in Grafana and 30 days in Sentry.
- Bad, because the free plans allow 3 Grafana users and 1 Sentry user.
- Bad, because a leaked Terraform state lets anyone send events to Sentry with the stored DSN and spend the 5,000-error quota until the key is replaced.

### Confirmation

Not confirmed by a test yet: no telemetry is exported at the time of writing. Before the first release that exports telemetry, a test sends a request carrying marked personal data through the collector and asserts that the marker does not appear in what is exported. A Grafana alert at 80 % of each free quota is part of the same release.

## Cost

Observability providers per scenario, USD per month (cost model of 2026-11-17, lean profile). The Pro and Team column is the cost model's Grafana Pro formula (USD 19 platform fee, usage within the included amounts at these volumes) plus Sentry Team at USD 29.

| Users | Grafana Free + Sentry Developer (chosen) | Grafana Pro + Sentry Team | Datadog      | CloudWatch + X-Ray |
| ----- | ---------------------------------------: | ------------------------: | ------------ | ------------------ |
| 0     |                                     0.00 |                     48.00 | not modelled | not modelled       |
| 1,000 |                                     0.00 |                     48.00 | not modelled | not modelled       |
| 5,000 |                                     0.00 |                     48.00 | not modelled | not modelled       |

The cost model would pay for Sentry Team from 150 users if the rule were to spend up to 2 % of revenue on it; this decision waits for the quota and seat triggers instead. The CloudWatch line in the cost model (USD 1.33 at 0 users) covers the server's own logs, not an alternative to Grafana.

## Upgrade Triggers

- Move to the paid plan of a provider when its usage passes 80 % of a free quota: more than 8,000 of Grafana's 10,000 active series, more than 40 of its 50 GB of logs or of traces, or more than 4,000 of Sentry's 5,000 errors in a month. The cost model's baseline of 8,000 active series already sits at that threshold, so any new series trips it.
- Move to Grafana Pro when more than 3 people need Grafana, and to Sentry Team when more than 1 person needs Sentry.
- Move to Grafana Pro before any telemetry has to carry personal data, so that the contractual data-protection obligations apply.

## More Information

- Grafana Cloud plans and free quotas: https://grafana.com/pricing/ (accessed 2026-11-17)
- Grafana Cloud Free: https://grafana.com/products/cloud/free-tier/ (accessed 2026-11-17)
- Grafana Labs Master Services Agreement, sections 2.1, 8.3 and 13.15: https://grafana.com/legal/msa/ (accessed 2026-11-17)
- Grafana Labs Terms of Service, which point to the MSA for Grafana Labs' software, including free trials: https://grafana.com/legal/terms/ (accessed 2026-11-17)
- Sentry plans, Developer and Team: https://sentry.io/pricing/ (accessed 2026-11-17)
- Sentry DSN, safe to keep public, secret part deprecated: https://docs.sentry.io/concepts/key-terms/dsn-explainer/ (accessed 2026-11-17)
- Terraform `sentry_key` resource and its stored attributes: https://registry.terraform.io/providers/jianyuan/sentry/0.15.8/docs/resources/key (accessed 2026-11-17)
- Sentry Terms of Service, sections 2.1 and 17: https://sentry.io/terms/ (accessed 2026-11-17)
