---
status: accepted
date: 2026-11-17
---

# Database: RDS for PostgreSQL 18 on a single-AZ db.t4g.small

## Context and Problem Statement

Sereno keeps each user's financial records in PostgreSQL. The schema relies on PostgreSQL 18 features (`uuidv7()`, temporal keys with `WITHOUT OVERLAPS` and `PERIOD` foreign keys), on forced row-level security per user, on `pgvector`, `pg_partman`, `pgcrypto` and `btree_gist`, and on point-in-time recovery. The database must sit next to the confidential compute host in the launch region, accept only TLS, let services sign in with IAM instead of stored passwords, and cost little while there are few users. Which managed PostgreSQL, on what instance, meets that at launch?

## Considered Options

- Amazon RDS for PostgreSQL, single-AZ
- Amazon RDS for PostgreSQL, Multi-AZ
- Amazon Aurora PostgreSQL Serverless v2
- Neon (Launch plan)
- Supabase (Pro with the PITR add-on)
- Self-managed PostgreSQL on EC2

## Decision Outcome

Chosen option: RDS for PostgreSQL 18, single-AZ, `db.t4g.small` with 20 GB of gp3 in the host's zone, because it is the cheapest managed option at launch that offers every required extension, IAM authentication, enforced TLS and PITR inside the same private network and AWS account as the host.

The class was `db.t4g.micro` until 2026-12-26. That day a drill applied an additive migration, a concurrent index and a backfill of a million rows while the API took 200 requests a second and a writer made 200 small updates a second, both signed in with IAM:

| Drill of 2026-12-26             | `db.t4g.micro` (1 GiB) | `db.t4g.small` (2 GiB) |
| ------------------------------- | ---------------------- | ---------------------- |
| Requests answered with an error | 257 of 119,514         | 0 of 120,002           |
| Swap used                       | about 375 MB           | 0 MB                   |
| Free memory under load          | about 80 MB            | about 560 MB           |

Performance Insights was off in both runs. With it on, as in production, the same drill on `db.t4g.small` answered all 120,002 requests, used no swap, left 550 MB free at its lowest and held no write for a second. Between the first two runs the drill also changed to open its connections before the migrations; that explains the client timeouts of the first run, not its errors.

Bulk writes have a cost of their own on two vCPUs: every two minutes a task of RDS's own takes the CPU, for about a second at a steady pace and for four to six right after a million rows were written at once, with or without Performance Insights. Some writes then waited over a second. So the drill lets its seeded table settle before it measures, and an import of that size runs in small, paced batches or outside busy hours.

Production settings: storage encrypted with Sereno's own KMS key, forced RLS on every user table, PITR with 7 days of retention, and automated backups copied to a second region. The waitlist table moves from Neon later.

On RDS, pg_partman maintenance runs from `pg_cron`, not from `pg_partman_bgw`. RDS does not allow `pg_partman_bgw` in `shared_preload_libraries`, and the `postgres18` family has no `pg_partman_bgw.*` parameters. The parameter group therefore preloads `pg_cron,pg_stat_statements`, sets `cron.database_name` to the application database, and sets `rds.force_ssl = 1`. A cron job calls `partman.run_maintenance_proc()`.

Smoke test on a `db.t4g.micro` (us-east-1a, 2026-11-17). The instance was reached through an SSM port-forwarding session on the host. Its security group admits 5432 only from the host's security group.

| Check                                        | Result                                                                                                                                                      |
| -------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Engine                                       | `PostgreSQL 18.6`, the newest 18.x that `describe-db-engine-versions` listed (18.1, 18.2, 18.3, 18.4, 18.6)                                                 |
| `server_version_major_is_18`                 | pass                                                                                                                                                        |
| `extensions_installed`                       | pass: `vector` 0.8.2, `pg_partman` 5.4.3, `pgcrypto` 1.4, `btree_gist` 1.8 (`pg_cron` 1.6)                                                                  |
| `uuidv7_is_version_7_and_ordered`            | pass                                                                                                                                                        |
| `without_overlaps_rejects_overlap`           | pass: an overlapping period raised `23P01`                                                                                                                  |
| `period_foreign_key_rejects_uncovered_child` | pass: a child outside its parent's period raised `23503`                                                                                                    |
| `forced_rls_hides_other_tenant_rows`         | pass: a role without `BYPASSRLS` saw only its own row and got `42501` when it inserted another user's row                                                   |
| `pgcrypto_sha256_vector`                     | pass                                                                                                                                                        |
| `pgvector_hnsw_nearest_neighbor`             | pass: the nearest-neighbour query used the HNSW index and returned row 1                                                                                    |
| `partman_scheduled_maintenance_premakes`     | pass: after `premake` went from 2 to 4, the pg_cron job added 2 partitions within 75 s, and the session never called maintenance                            |
| TLS enforced                                 | a connection with `sslmode=disable` was refused (`no pg_hba.conf entry ... no encryption`); the others used `sslmode=verify-full` against the RDS CA bundle |
| IAM authentication                           | `smoke_iam` (granted `rds_iam`) connected with a token from `aws rds generate-db-auth-token` over TLSv1.3                                                   |
| PITR lag                                     | 30 min after creation, `LatestRestorableTime` was 262 s behind the clock (threshold 300 s)                                                                  |

The smoke instance used the AWS-managed `aws/rds` key and kept backups for 1 day. The customer-managed key, the 7-day retention and the cross-region backup copy are production settings that this test did not exercise.

### Consequences

- Good, because every feature the schema needs passed on the exact engine planned for launch.
- Good, because services sign in with short-lived IAM tokens over TLS, and the database security group admits 5432 only from the host's security group.
- Good, because it costs USD 25.66 a month at launch and stays in Sereno's own network and account. Neon costs less (USD 19.80), but its Launch plan has no private networking.
- Bad, because one zone is one point of failure. A zone outage means restoring from PITR: the restorable point was under 5 minutes behind in this test, and the restore time was not measured.
- Bad, because a `t4g` class runs on CPU credits. Sustained load beyond the baseline is billed as Unlimited credits, and the cost model does not price those yet.
- Bad, because partition maintenance depends on a `pg_cron` job, which has to exist in every environment and be monitored.

### Confirmation

`infra/smoke/terraform/tests/postgres.tftest.hcl` asserts the engine, the class, single-AZ, PITR, the preloaded scheduler, `rds.force_ssl`, IAM authentication, encryption and that the database is private. `infra/smoke/postgres/check.sql` runs every SQL check in the table and exits non-zero on the first failure, ending with `SMOKE OK`. Against PostgreSQL 17 it stops at `server_version_major_is_18` and exits 3.

## Cost

Database per scenario, lean profile, us-east-1, on-demand (cost model run on 2026-12-26). Cross-region copies are a separate line in the model and also include document storage.

| Users | Instance     | Storage | Monthly cost (USD) |
| ----- | ------------ | ------- | -----------------: |
| 0     | db.t4g.small | 20 GB   |              25.66 |
| 1,000 | db.t4g.small | 27 GB   |              26.89 |
| 5,000 | db.t4g.large | 127 GB  |             111.10 |

Alternatives, USD per month:

| Option                                                                          |      0 |  1,000 |        5,000 |
| ------------------------------------------------------------------------------- | -----: | -----: | -----------: |
| RDS single-AZ (chosen)                                                          |  25.66 |  26.89 |       111.10 |
| Neon Launch                                                                     |  19.80 |  28.80 |        71.95 |
| Supabase Pro + 7-day PITR                                                       | 125.00 | 125.00 |       125.00 |
| Aurora Serverless v2, writer and reader at 0.5 ACU minimum (enterprise profile) |  87.71 | 105.92 | not modelled |

Adding a second zone (Multi-AZ database plus a second host and a load balancer) costs USD 119.54 more per month at 100 users, 120.44 at 1,000 and 264.97 at 5,000.

Neon is cheaper at launch and at 5,000 users. According to the launch cost review, however, its Launch plan has no private networking and no SOC 2, Neon holds the encryption key at rest, and it adds another data processor under Ley 1581. Supabase charges USD 100 a month for PITR alone. A self-managed PostgreSQL on EC2 was not priced: it would need its own backups, PITR, patching and failover.

## Upgrade Triggers

- Move to Multi-AZ at 600 paying users or before 2027-07-01 (start of the income-tax filing season), whichever comes first.
- Move to `db.t4g.medium` at 2,434 users and `db.t4g.large` at 4,867.
- Move to Aurora only when a feature needs storage-level cloning or a global database.

## More Information

- Smoke sources: `infra/smoke/terraform/postgres.tf`, `infra/smoke/postgres/check.sql`.
- pg_partman on RDS uses pg_cron: https://docs.aws.amazon.com/AmazonRDS/latest/UserGuide/PostgreSQL_Partitions.html (accessed 2026-11-17)
- RDS certificate bundle used for `verify-full`: https://truststore.pki.rds.amazonaws.com/global/global-bundle.pem (accessed 2026-11-17)
- Allowed `shared_preload_libraries` and the `cron.*` parameters come from `aws rds describe-engine-default-parameters --db-parameter-group-family postgres18` (2026-11-17).
