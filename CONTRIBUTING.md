# Contributing

The rules in [AGENTS.md](AGENTS.md) apply to every change, whether it is written by a person or an agent. This file adds the workflow.

## Workflow

1. Branch from `main` with an English name (`feat/...`, `fix/...`, `chore/...`).
2. Commit with Conventional Commits.
3. Open a PR. CI must be green and the Vercel preview must be checked.
4. Get explicit approval, then merge to `main`. Merging publishes sereno.finance once the production deployment passes its Deployment Checks (below).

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

Without `BASE_URL` the tests start `pnpm start` on `http://localhost:3000`, so build first. For protected previews set `VERCEL_AUTOMATION_BYPASS_SECRET`. The `visual` workflow runs the same procedure on demand, and on every production deployment as a Deployment Check.

## Production releases of the web

Vercel builds every push to `main`, but serves it on sereno.finance only once its Deployment Checks pass. `production-checks.yml` runs them when Vercel reports the deployment ready: Lighthouse CI and the visual parity suite against the deployment's own URL, from the commit it was built from, and sets the commit statuses `Vercel - sereno: lighthouse` and `Vercel - sereno: e2e`. Previews get Lighthouse only, as `Vercel - sereno: lighthouse (preview)`.

Vercel has no API for the required checks, so set them once by hand, and only once the repository has GitHub Actions minutes for them every month: a required check that never runs keeps every production deployment unpublished. The project's **Settings → Build and Deployment → Deployment Checks → Add Checks**, provider **GitHub**, then select `Vercel - sereno: lighthouse` and `Vercel - sereno: e2e` (they are listed once each has run). Keep automatic aliasing for production on (**Settings → Environments → Production**).

A deployment whose checks fail stays unpublished; **Force Promote** on its deployment page publishes it anyway, for a deliberate visual change that the parity suite rejects. Vercel documents no CLI or API equivalent: `vercel promote` has no force option, and its docs do not say whether it overrides failing checks, so bypass them only from the dashboard. When the checks cannot run at all, the workflow marks them errored and opens an issue "Deployment Checks of <commit> could not run".

When the web's availability SLO burns fast in prod, `rollback-web.yml` rolls production back to the deployment before (infra/README.md, "Observability") and opens the issue "Web SLO fast burn in prod". A rollback turns off the auto-assignment of production domains, so later pushes build but do not go live. Once the fix is merged and its production deployment has passed its checks, promote it, which serves it and turns auto-assignment back on:

```bash
vercel promote <url of the fixed deployment> --scope <team>
```

or use **Manage** on the project's production deployment tile, then close the issue.

## Comparing against other products

`pnpm bench` measures Sereno and the products in `tests/benchmark/targets.ts` with the same browser profiles (mobile, tablet, desktop) and writes `tests/benchmark/.out/<run>/report.md` and `report.json`:

```bash
pnpm bench --sereno-url=https://sereno.finance --flow=home
pnpm bench --sereno-url=<origin> --targets=<id>,<id> --runs=2
```

It exits with 1 when any Sereno flow could not be measured, when Sereno breaks an error budget, or when it is worse than the best rival on any metric. `--runs=2` also writes `stability.json`. Set `CRUX_API_KEY` to add CrUX field data. For protected previews set `VERCEL_AUTOMATION_BYPASS_SECRET` (or name another variable with `--bypass-secret-env`); it is sent only to Sereno's origin. Browsers come from `pnpm --filter benchmark exec playwright install chromium`.

The third-party budget of 3 counts hosts in the harness and requests in the Lighthouse CI assertions of `apps/web/lighthouserc.json`.

## Tables with a user's data

- `user_id` leads the primary key and every foreign key between a user's own tables, so such a key can never point at another user's row. It references `person ON DELETE CASCADE`: erasing a person erases the rest.
- Row-level security is enabled and forced, with the `own_rows` policy of `0003_core_schema.up.sql`. Services open a transaction with `Store::unit_of_work(user)`; a query outside one fails instead of returning nothing. On 100,000 people the policy adds 0 to 2 % to the median read by user (2026-12-26, pgbench, 133 µs against 134 µs).
- Row-level security binds `migrator` too. A migration that reads or checks existing rows (a backfill, `VALIDATE CONSTRAINT` on a foreign key) runs `ALTER TABLE ... NO FORCE ROW LEVEL SECURITY` on the tables involved, does its work, and forces it again. Never set `app.user_id` to get past the error: the check then sees no rows and passes over bad ones.
- Services may insert and read, update only the columns that change in a row's life or a person may need to correct, and delete nothing.
- Money is `*_minor bigint` with a `currency`. Values from a fixed list are `text` with a `CHECK`.
- Names, account numbers and other sensitive text go encrypted in `sealed`, never in a column of their own.

`crates/store/tests/core_schema.rs` checks every table with a `user_id`, new ones included, and expects its seed to put one row in each.

### The ledger

`ledger_transaction` and `posting` hold double-entry transactions that are never edited: a mistake is reversed and posted again. `ledger` builds them (`TransactionDraft::balance`), `UnitOfWork::post` numbers and chains them, and the database refuses on its own what does not balance or changes what was posted.

- Each currency sums zero, and memo accounts (money set aside) apart from the rest.
- A person's transactions are numbered without gaps. A figure someone may dispute is kept with the number it was computed at (`UnitOfWork::last_sequence`), and `UnitOfWork::balances(day, number)` gives it again. An instant is less exact: a transaction is stamped when it is posted and seen when its unit of work commits.
- Each row carries the hash of the one before. The database keeps the last number and hash in `person`, so `UnitOfWork::broken_link` finds the first altered or missing row, the last ones included (of a run rewritten with valid hashes, its last row); the encoding it depends on (`BalancedTransaction::link`) never changes, so a new kind of data needs a new encoding version.
- Posting locks the person until the unit of work ends. Keep units short and post for one person at a time.

Measured on 2026-12-27 against a local container without `fsync`: a transaction of four postings commits in 1.6 ms at the median and 2.6 ms at p99 with 8 clients; a balance over 50,000 postings takes 7.7 ms and 9.2 ms.

### Where a transaction came from

`UnitOfWork::record` puts in the ledger a whole reading of a document, an email, a message or an entry of the person. `source_reading` keeps each reading put in force and `origin` which one posted each transaction, with its page and line.

- A source is known by its id (`ledger::SourceKey`). When it arrives again nothing is written, unless a better extractor read it: a parser over a model, the person over both, or a later version of the same one (`Extractor::replaces`). Then `record` answers `None`. A new parser or model for the same sources keeps the name and raises the version.
- A better reading is compared whole with what the source has in the ledger, by what each fact says: what is the same stays, what is gone is reversed on its own day, and what is new is posted. So give it complete, and only once it adds up to the source's own totals.
- What the person reversed does not come back. While something they removed is no longer read, what a better reading finds new in that source is not posted but told in `Recorded::ask`: save the question in the same unit of work, and answer it with `UnitOfWork::accept`.
- A reading without facts is refused: a format that changed looks like that.
- 1,000 facts take 1.6 s, with the person locked meanwhile (2026-12-27, local container).
- The fingerprints are HMACs with a key of each person. Neither the key nor the encoding can ever change, or every source would be posted again. For the same reason, rolling back the migration that made these tables means losing track of what was read.
- The same payment told by two sources, an email and a statement, is two facts here. Matching them is the job of whatever reads the sources.

### Transfers between a person's own accounts

What a source tells is posted against `unclassified`. `UnitOfWork::settle_transfers` pairs what left one of the person's accounts with what came into another (`ledger::find_transfers`) and takes both out of `unclassified` through `internal_transfer_clearing`, each on its own day, so between the two days the money is on its way. Paying their own card is a transfer too.

- It is recorded without asking only when one side gives the other's number, phone or key, the other does not give someone else's, and neither could go with another movement. `account_identifier` keeps the fingerprints, made as `posting.counterparty_hmac` is; a phone may name several wallets. The same amount within a few days only looks like a transfer, and is returned to ask the person (`confirm_transfer`, `reject_transfer`). A name is never enough.
- Only what is recorded can be weighed: if the true other side has not been read yet, an equal movement may take its place. When the true one is read, the recorded pair is returned to ask about.
- The original transaction is not touched. `classification` tells what each classifying one is about, and reversing the original undoes the transfer first. A half is never reversed alone.
- A rejected pair is not told again. If its source is read again and its movements get new numbers, it is asked, never recorded alone.
- 1,000 new transfers take 7 s to record, with the person locked meanwhile; with nothing new, 50,000 transactions take 0.4 s (2026-12-27, local container, unoptimized build).
- A fee goes in its own transaction or against its own category: a movement with two parts in `unclassified` is not paired.
- Dollars that arrive as pesos, or the other way, are an exchange on the day the dollars moved, so settling never changes what `holding` tells. They are told by the official rate of the day either side moved: from a tenth less to 3 % more, a range we chose wide enough for what wallets keep. Without a rate they wait. Amounts that are only close prove little, so they are recorded without asking only when each side gives the other.

### Exchange rates

`exchange_rate` holds the official rate in force on each day, and `exchange_rate_source` which official sources gave it, each with its answer word for word (`rate_response`). A rate with two sources is confirmed. Rates are integers times 10^8 (`ledger::RateValue`), and `Rate::convert` rounds once, to the cent, halves away from zero. `Store::official_rate` answers `None` for a day it does not know; show it as pending, never with another day's rate. A saved rate never changes: a different value for the same day is a `RateConflict`.

The worker loads them every hour, one day ahead, and leaves out a day that is in doubt: it logs why and asks again. Once the sources differ on a day (`disputed_rate`), only both together can settle it. Only a person can settle a day whose saved rate is wrong: compare it with the [Superfinanciera's certificate](https://www.superfinanciera.gov.co/publicaciones/60819/tasa-de-cambio-representativa-del-mercado-trm-60819/) and correct it in a migration that says why, since the receipts issued with it have to be corrected too.

### Money in dollars

The ledger keeps dollars as dollars. What they are worth in pesos is worked out each time, from postings and official rates that never change, and is stored nowhere: a movement recorded late changes every lot after it.

- `UnitOfWork::holding` gives what is left and, for each time dollars left, the exchange difference: their value at the official rate of that day minus their cost at the rates of the days they came in ([art. 288 ET](https://normograma.dian.gov.co/dian/compilacion/docs/estatuto_tributario.htm)). The law fixes no method, so `LotMethod` offers first in first out and weighted average ([Oficio DIAN 8230 de 2018](https://normograma.dian.gov.co/dian/compilacion/docs/oficio_dian_8230_2018.htm)).
- Moving dollars among the person's own money accounts is not a disposal. That is our reading of the law, not a ruling. Receivables, investments and debts are not covered.
- `UnitOfWork::conversions` gives the rate the person got and how far it was from the official one (`Conversion::spread`). That is not part of the exchange difference, and a fee posted apart is in neither.
- A transfer between their own accounts recorded as two unclassified movements still counts as dollars that left and others that came in, until it is recorded as a transfer.
- A reversed transaction never happened, whatever the day of its reversal. `balances` differs: there a reversal is one more entry, on its own day.
- A rate given by one source so far counts like a confirmed one.
- Dollars that leave without having been seen coming in are `uncovered`, and a lot from an opening balance is `estimated`. Say so next to the figure.
- A day without an official rate is `RateMissing`: show it as pending.

Queries use `sqlx::query!`, checked at compile time against the metadata in `.sqlx`. After changing a query or a migration, update it with [sqlx-cli](https://github.com/launchbadge/sqlx/tree/main/sqlx-cli) 0.9.0:

```bash
docker compose up --detach --wait postgres
export DATABASE_URL=postgres://sereno:sereno@127.0.0.1:5432/sereno
cargo sqlx migrate run --source crates/store/migrations
cargo sqlx prepare --workspace
```

### What is sealed

Names, account and document numbers, descriptions and message ids go in a row's `sealed` column, encrypted by `crates/vault` under a key of the person's own. Amounts, dates and categories stay readable to the database, which adds them up.

- A sealed value opens only in the row it was sealed for: person, kind of row and row id are authenticated. So the row's id is chosen before sealing, and a kind's name in `Entity` never changes. The message says whose it is, but not the kind nor the row.
- One message per row, not per field: each carries some 280 bytes of its own.
- Destroying a person's key leaves everything it sealed unreadable, backups of the database included. A running process stops using it after `kept_for`. The key table's own backups keep it for 35 days, so restoring one means destroying again the keys destroyed since.
- Somebody whose key was destroyed never gets another under the same id.
- The `*_hmac` columns of a person's rows are made with a secret of their own, kept sealed in `person_key`. `Vault::make_fingerprint_key` makes it before `UnitOfWork::create_person` saves both, and nothing can change it afterwards. `Vault::open_fingerprint_key` gives what `ledger::SourceKey` needs. The exception is `person.document_number_hmac`: one document may not have two people, so it is made with a key common to all, `Vault::document_key`, which lives in the key store like the rest and is read once when a service starts. `KeyAdmin::create_document_key` makes it once, when the store is new. A copy of the database alone does not give the numbers away; whoever takes over a running service could take this key and try them all. Unlike the others, this column still tells whether a given document had an account after its person's key is destroyed, until the row is erased and the backups that hold it expire.
- Receipts of the tax engine are signed with `Vault::receipt_signer`, whose secret also lives in the key store. `KeyAdmin::create_receipt_key` makes each version once. Write down its public key in the repository the day it is made, and of which environment it is, since staging and production give them the same names: `SignedReceipt::verify` needs it for as long as the receipts have to be checked, even if the store is lost. If the secret may be known to somebody else, sign with the next version; and also if it is missing from a store restored from a copy, never make it again. The date in a receipt is signed with that same key, so it does not tell which ones were forged: the ones we kept do.
- Files go to the documents bucket through `Files`, encrypted whole and up to 25 MiB, each bound to its person and document. Save the file before its row in `document`. A removed file is gone at once for everybody, and from the versions and the other region's copy after 35 days.
- `Vault` only reads keys. `KeyAdmin` makes, renews and destroys them, with permissions the server's role does not have; its documentation lists them.
- `VaultError::Unavailable` may work later; `Rejected` never will.
- `scripts/vault/aws-drill.sh` tries all of it against AWS itself, in the staging account and with the server's permissions: three renewals, the other region, 60 people at once, files, the keys for documents and receipts, and a key destroyed. Run it after changing `crates/vault` or updating the encryption library. It takes a minute and costs cents.

### What a person is told

Every figure is worked out from the ledger when it is asked for and stored nowhere, so it cannot differ from it. Each takes the number the ledger had reached, and gives the same answer again for it.

- `UnitOfWork::position` is what they have and owe on a day: money, on its way, set aside, receivable and debts. What is available is the money that is not set aside nor about to leave.
- `UnitOfWork::results` is what each business, and the person apart from them, earned and spent. What is still unclassified is told beside it: it is neither yet.
- `UnitOfWork::crossings` is what went from a business to the person or to another business, and back. In each movement, whoever has less without having spent it gave it, and whoever has more without having earned it received it: money moved between their accounts, a purchase one paid for the other, or a sale of the shop charged in the person's wallet. So what a business holds changes by its profit, its unclassified money and its crossings. The identity is in pesos and once transfers have arrived: one crosses on the day it left. A receivable or payable without its business is told as the person's, and one opening balance for several accounts can show a crossing that never happened.
- `UnitOfWork::reported` is what banks and card issuers see: every deposit into a bank account or dollar wallet, own transfers included, shared out among all it came from, and what was charged to cards by what it paid for. Opening balances and what was reversed are not in it. It decides nothing about taxes: which of it counts is for the tax rules.
- `UnitOfWork::debt_cost` is the effective annual rate of a debt, in its own currency: the one at which what they received is worth what they paid and still owe, on the days it happened, as in the `XIRR` of spreadsheets. The caller says which categories are the price of a debt. When it cannot tell, it says why: a debt nobody recorded the interest of is `NoCostRecorded`, never 0 %. A rate counts only the costs that were recorded, so whoever shows it should ask whether they are all there. Interest is told as the cost of the debt it was recorded in one movement with: on a line of its own it is missing from its loan, and paid with a card it counts as the card's. What is unclassified on a card counts as a purchase.
- What an exchange cost is in no result: `conversions` and `holding` tell it.
- An account belongs to one business, or to the person, for good. If it changes hands, open another: past figures read the business from the account.
- In `results` and `crossings` a reversed transaction never happened, whatever the day of its reversal; in `position` a reversal is one more entry, as in `balances`.
- All are in pesos. Dollars count at the official rate of their day, one transaction at a time, and a day without a rate is `RateMissing`.
- For someone with 22,000 transactions in two years, a month takes 14 ms (`results`) and 40 ms (`crossings`), a whole year about 140 ms each, and `position` 9 ms; `reported` takes 16 ms and 120 ms with as many in a year (2026-12-27, local container, unoptimized build, tables analyzed). In tables just filled and not analyzed yet, a year of `crossings` takes 4 seconds: run `ANALYZE` after loading many.

## Database migrations

Migrations live in `crates/store/migrations` and are applied by `api migrate` (`store::migrate::run_migrations`) as the `migrator` database user, before a new version of the API serves. The previous version keeps serving while they run, and a deploy that fails is rolled back by running the previous binary, never by reverting the schema. So every migration must work with the version before it (N-1):

- **Expand, then contract.** Add a column, table or index in one release; start using it in the next; drop what the old version reads only once no running version reads it. A rename is an add, a dual write, a backfill and, later, a drop.
- **New columns** are nullable or have a constant default, which PostgreSQL adds without rewriting the table. Add `NOT NULL` to an existing column with a `CHECK (...) NOT VALID` constraint, `VALIDATE CONSTRAINT` in a later migration, then `SET NOT NULL`.
- **Locks.** The migration session waits at most 3 s for a lock (`lock_timeout`) and 10 minutes for a statement (`statement_timeout`). A migration blocked by a long transaction fails with `55P03` instead of stalling every query queued behind it; run it again. Keep each statement's lock short, and never change these settings in a migration (`SET`, `RESET`, `set_config`), as a pasted `pg_dump` header does.
- **Indexes on existing tables** use `CREATE INDEX CONCURRENTLY`, alone in a file whose first line is `-- no-transaction`. sqlx sends a file as one query, and PostgreSQL runs a query of several statements as one implicit transaction, where `CONCURRENTLY` is refused, so such a file holds exactly one statement. A build that fails leaves an `INVALID` index behind; the next run of `api migrate`, holding the migrations lock, drops it before migrating (unless another session is still building it), so the same file builds it again. If `api migrate` keeps failing with `42P07` (`relation ... already exists`) on that file, something other than autovacuum held the table's `ShareUpdateExclusiveLock` (a manual `VACUUM`, `ANALYZE` or index build, or a long `ALTER TABLE`): wait for it to end, or check `pg_locks` and `pg_stat_activity`, and run it again. Never write `IF NOT EXISTS` there: it would keep the invalid index.
- **Backfills** run in batches that commit as they go, so no transaction holds row locks for long: one `DO` block in its own `-- no-transaction` file, with a `COMMIT` after each batch (transaction control works only in a block that is the whole query). The block must finish within the 10-minute statement timeout; a longer backfill belongs in a worker job.

  ```sql
  -- no-transaction
  DO $$
  BEGIN
    LOOP
      UPDATE account SET country = 'CO'
      WHERE id IN (SELECT id FROM account WHERE country IS NULL LIMIT 1000);
      EXIT WHEN NOT FOUND;
      COMMIT;
    END LOOP;
  END
  $$;
  ```

- **Roles and extensions.** `migrator` owns what it creates and grants the other users (`app_api`, `app_worker`, `erasure`, `restore_validator`) what they need; it cannot create roles or untrusted extensions. A new untrusted extension or a new user goes into `infra/scripts/db-bootstrap.sql`, which runs as the RDS master user, and a migration only refers to it.
- **Checks.** A pull request that touches `crates/store/migrations` runs squawk (`.squawk.toml`) on the migrations it adds, and the tests of the base branch against the new migrations (`tests/migrations/schema-compat.sh <base-ref>` runs the same locally). A rename or drop in one step fails the second; use expand and contract instead.
- **Down migrations** exist for local development and tests. `crates/store/tests/migration_conventions.rs` checks these file rules.

## Pull requests

- Link the official documentation and reference repositories of every external service you integrate.
- Never include personal data, credentials or fiscal figures typed by hand.
