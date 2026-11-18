#!/usr/bin/env bash
# Verifies the local stack: both services healthy, the production Postgres checks pass on the local database,
# and the Temporal dev server answers.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$root"

docker compose up -d --wait

# pg_cron runs jobs only in cron.database_name, so the checks run in the database the setting names.
database="$(docker compose exec -T postgres psql -U sereno -d postgres -Atc 'SHOW cron.database_name')"
PGPASSWORD="${POSTGRES_PASSWORD:-sereno}" psql -h 127.0.0.1 -p "${POSTGRES_PORT:-5432}" -U sereno -d "$database" \
  -v ON_ERROR_STOP=1 -f infra/smoke/postgres/check.sql

temporal operator cluster health --address "127.0.0.1:${TEMPORAL_PORT:-7233}"
