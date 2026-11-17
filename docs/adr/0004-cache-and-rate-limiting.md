---
status: accepted
date: 2026-11-17
---

# Cache and rate limiting: no dedicated cache, state in PostgreSQL or in process memory

## Context and Problem Statement

The API and the workers need a few kinds of short-lived shared state: login sessions and passkey ceremonies, rate limits per user and per IP, cost guards that reserve a budget before a paid call (an AI model, a WhatsApp message), and invalidation of in-process caches when a record changes. At launch all of this runs on one server in us-east-1 (launch region, pending ADR 0001), next to a single RDS for PostgreSQL 18 instance (ADR 0003). Does that state need a dedicated cache service, and if not, where does it live?

## Considered Options

- No dedicated cache: PostgreSQL tables plus process memory, with `LISTEN/NOTIFY` to invalidate
- Amazon ElastiCache Serverless for Valkey
- Valkey installed on the launch server

## Decision Outcome

Chosen option: no dedicated cache, because with one API process on one server, PostgreSQL already gives the atomicity this state needs, and a second data store would add a service to secure, monitor and pay for without removing any load that matters at this scale.

- Sessions and passkey ceremonies live in PostgreSQL tables with an expiry column. Rows are deleted by expiry, and the tables are covered by the same row-level security, encryption at rest and PITR as the rest of the database.
- Rate limits and cost guards use one atomic statement per check: `INSERT … ON CONFLICT … DO UPDATE … WHERE` on a counter row, so two concurrent requests cannot both pass a limit. Counter tables are partitioned by day and keep 7 days.
- Read-mostly lookups (configuration, catalogues) are cached in the memory of each process. A writer sends `NOTIFY` on a channel after it commits, and every process that runs `LISTEN` on that channel drops its copy. PostgreSQL delivers a notification only when the sending transaction commits, so a reader never drops its cache for a change that was rolled back.
- Nothing in this state is the only copy of a user's data: losing it logs users out or resets a counter.

This decision was not load-tested. The atomic counter statement and the `LISTEN/NOTIFY` behaviour come from the PostgreSQL documentation, and the latency limit in Upgrade Triggers is the measurement that ends it.

### Consequences

- Good, because there is no extra service, network path, credential or bill line. ElastiCache Serverless would add USD 6.13 a month at 0 users.
- Good, because this state gets the same encryption, row-level security, backups and audit trail as the rest of the database.
- Good, because a single atomic statement per check is simpler to reason about than a script that runs inside a cache.
- Bad, because every rate-limit check and cost-guard reservation is a write to PostgreSQL. On a `db.t4g.micro` those writes spend the same CPU credits as the product's queries.
- Bad, because a process-memory cache is only valid while there is one process per service. A second API server needs `LISTEN` in every process, or a shared cache.
- Bad, because `NOTIFY` is not durable: a process that is disconnected when a notification is sent misses it, so each process must drop its whole cache when it reconnects.

### Confirmation

Not confirmed by a test yet: the counter and session tables do not exist at the time of writing. When they ship, their migrations carry a concurrency test in which many sessions race on one counter and no more than the limit pass. The p99 latency of the rate-limit, cost-guard and session statements is exported as a metric from the first release, and its alert is the second Upgrade Trigger below.

## Cost

Cache per scenario, USD per month, from the cost model of 2026-11-17. The chosen option adds no line: its storage and CPU are part of the database line in ADR 0003. The ElastiCache line is the cost model's enterprise-profile formula (100 MB minimum metered storage plus ECPUs per user) evaluated at each scenario.

| Users | No dedicated cache (chosen) | ElastiCache Serverless for Valkey | Valkey on the launch server |
| ----- | --------------------------: | --------------------------------: | --------------------------: |
| 0     |                        0.00 |                              6.13 |                not modelled |
| 1,000 |                        0.00 |                              6.14 |                not modelled |
| 5,000 |                        0.00 |                              6.19 |                not modelled |

A Valkey process on the launch server has no separate bill. It would take memory from the parent instance, which already has about 3 GiB available while the enclave runs (ADR 0002), and it would add a service to patch and secure.

## Upgrade Triggers

- Add a shared cache when a second API server is added, which the cost model reaches at 8,343 users.
- Add a shared cache when the p99 latency of the rate-limit, cost-guard or session statements in PostgreSQL stays above 5 ms for 7 consecutive days.

## More Information

- `NOTIFY` is delivered only when the sending transaction commits: https://www.postgresql.org/docs/18/sql-notify.html (accessed 2026-11-17)
- `INSERT … ON CONFLICT DO UPDATE` is atomic for a conflicting row: https://www.postgresql.org/docs/18/sql-insert.html (accessed 2026-11-17)
- ElastiCache Serverless for Valkey pricing, USD 0.084 per GB-hour, USD 0.0023 per million ECPUs, 100 MB minimum metered storage: https://aws.amazon.com/elasticache/pricing/ (accessed 2026-11-17)
