# Contributing

The rules in [AGENTS.md](AGENTS.md) apply to every change, whether it is written by a person or an agent. This file adds the workflow.

## Workflow

1. Branch from `main` with an English name (`feat/...`, `fix/...`, `chore/...`).
2. Commit with Conventional Commits.
3. Open a PR. CI must be green and the Vercel preview must be checked.
4. Get explicit approval, then merge to `main`. Merging publishes sereno.finance.

## Setup

- Node from `.node-version`, pnpm from `packageManager` (enable it with `corepack enable`).
- Rust from `rust-toolchain.toml` (rustup installs it on first use).
- `cargo install --locked cargo-nextest@0.9.150 cargo-deny@0.20.2` for the Rust checks.
- Playwright browser: `pnpm --filter web exec playwright install chromium`.

## Local development

The local stack needs Docker and costs nothing: no AWS account is involved.

```bash
docker compose up -d --wait
bash infra/local/check.sh
cp .env.local.example .env.local
```

- `postgres`: PostgreSQL 18 on `127.0.0.1:5432` (user, password and database `sereno`) with pgvector, pg_partman and pg_cron, and the same `shared_preload_libraries` and `cron.database_name` as the RDS parameter group. `check.sh` runs `infra/smoke/postgres/check.sql`, the check RDS passed, against it (about 80 seconds, one pg_cron cycle).
- `temporal`: `temporal server start-dev` on `127.0.0.1:7233`, web UI on `http://127.0.0.1:8233`, namespace `default`. It needs no API key and does not encrypt payloads.
- `otel-collector`: the production OpenTelemetry Collector configuration (`infra/collector/collector.yaml`) with the `local.yaml` overlay, OTLP on `127.0.0.1:4317` (gRPC) and `127.0.0.1:4318` (HTTP, bearer token `local`). It scrubs and samples as in production and prints the result instead of sending it to Grafana Cloud: `docker compose logs -f otel-collector`.
- `docker compose down` stops the stack and keeps its data; add `--volumes` to erase it.

## Checks

Run what CI runs before pushing.

| Check                          | Command                                                 |
| ------------------------------ | ------------------------------------------------------- |
| Install                        | `pnpm install --frozen-lockfile`                        |
| Formatting                     | `pnpm format:check` (`pnpm format` fixes it)            |
| Dependency audit               | `pnpm audit --prod --audit-level high`                  |
| Lint, types, unit tests, build | `pnpm turbo run lint typecheck test build`              |
| Rust format                    | `cargo fmt --all --check`                               |
| Rust lints                     | `cargo clippy --workspace --all-targets -- -D warnings` |
| Rust tests                     | `cargo nextest run --workspace --profile ci`            |
| Rust dependencies              | `cargo deny check`                                      |

## Visual parity

The web app must render identically to production. Record the baseline, then compare a target:

```bash
BASE_URL=https://sereno.finance pnpm --filter web test:e2e --update-snapshots=all
BASE_URL=<target url> pnpm --filter web test:e2e
```

Without `BASE_URL` the tests start `pnpm start` on `http://localhost:3000`, so build first. For protected previews set `VERCEL_AUTOMATION_BYPASS_SECRET`. The `visual` workflow runs the same procedure on demand.

## Comparing against other products

`pnpm bench` measures Sereno and the products in `tests/benchmark/targets.ts` with the same browser profiles (mobile, tablet, desktop) and writes `tests/benchmark/.out/<run>/report.md` and `report.json`:

```bash
pnpm bench --sereno-url=https://sereno.finance --flow=home
pnpm bench --sereno-url=<origin> --targets=<id>,<id> --runs=2
```

It exits with 1 when any Sereno flow could not be measured, when Sereno breaks an error budget, or when it is worse than the best rival on any metric. `--runs=2` also writes `stability.json`. Set `CRUX_API_KEY` to add CrUX field data. For protected previews set `VERCEL_AUTOMATION_BYPASS_SECRET` (or name another variable with `--bypass-secret-env`); it is sent only to Sereno's origin. Browsers come from `pnpm --filter benchmark exec playwright install chromium`.

The third-party budget of 3 counts hosts in the harness and requests in the Lighthouse CI assertions of `apps/web/lighthouserc.json`.

## Pull requests

- Link the official documentation and reference repositories of every external service you integrate.
- Never include personal data, credentials or fiscal figures typed by hand.
