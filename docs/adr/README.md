# Architecture decision records

Infrastructure decisions are recorded in [MADR 4](https://adr.github.io/madr/) format. `check.sh` enforces the required sections, a cost table for 0, 1,000 and 5,000 users, measurable upgrade triggers and dated sources; run it with `bash docs/adr/check.sh`.

| ADR                                                 | Status   | Decision                                                                                |
| --------------------------------------------------- | -------- | --------------------------------------------------------------------------------------- |
| [0002](0002-confidential-compute.md)                | accepted | Nitro Enclaves on an m7g.large, data key bound to PCR0 and PCR8                         |
| [0003](0003-postgres.md)                            | accepted | RDS for PostgreSQL 18, single-AZ db.t4g.micro, pg_partman through pg_cron               |
| [0005](0005-workflow-engine-and-worker-language.md) | accepted | Temporal Cloud over its public endpoint with API keys, Rust workers, encrypted payloads |
