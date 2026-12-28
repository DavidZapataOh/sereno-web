# infra

Terraform for Sereno's AWS accounts. Region `us-east-1`; Terraform `1.17.1`.

| Root                        | Account                             | Applied by                                         |
| --------------------------- | ----------------------------------- | -------------------------------------------------- |
| `organization`              | management                          | the founder, `AWS_PROFILE=sereno`                  |
| `bootstrap`                 | management, staging, prod           | the founder, `AWS_PROFILE=sereno`                  |
| `envs/staging-temporal`     | staging                             | the founder, once before the first staging session |
| `envs/prod`, `envs/staging` | prod, staging                       | the founder, `AWS_PROFILE=sereno`                  |
| `envs/observability`        | Grafana Cloud (state in management) | the founder                                        |
| `envs/recovery`             | prod, staging (in us-east-2)        | the recovery procedure and `region-drill.sh`       |

## Preconditions

- `AWS_PROFILE=sereno` reaches the management account; member accounts are reached through `OrganizationAccountAccessRole` (`assume_role_arn` in Terraform, `infra/scripts/in-account.sh` for the CLI). No SSO, no static keys in member accounts.
- The member accounts `sereno-staging` and `sereno-prod` exist (`organization`).

## Bootstrap

`bootstrap` creates, per account:

- `sereno-tfstate-<account_id>`: Terraform state of every root in the account. Versioned, SSE-S3, TLS only, public access blocked, and denied to every principal except the founder (`OrganizationAccountAccessRole` in member accounts, the applying user in management) and the two Terraform roles. Locking uses the S3 lock file (`use_lockfile`), so there is no lock table.
- In staging and prod only:
  - GitHub's OIDC provider and three roles. `github-terraform-plan` (`ReadOnlyAccess`; reads the state and writes only `*.tflock`; denied Caddy's certificates under `caddy/`, DynamoDB items, log contents, RDS log files, Run Command output and EC2 consoles, listed below) trusts pull requests and `main`. `github-terraform-apply` (`AdministratorAccess`; reads and writes the state) trusts only `.github/workflows/infra.yml` running on `main` (`sub` and `job_workflow_ref`), in staging also `.github/workflows/staging.yml` on `main`, which brings sessions up and down, and `.github/workflows/region-drill.yml` on `main` ("Regional recovery" below), and in prod also `.github/workflows/backup-checks.yml` on `main`, which tries as the administrator to delete a locked recovery point ("Backups" below). In staging its maximum session is 6 hours instead of one, because the region drill runs that long; the limit belongs to the role, so any workflow its trust admits may ask for that long, and the trust is what limits who can. `github-deploy` (no state access) publishes and signs releases (`s3:PutObject` under `releases/`; the release key's policy lets it sign) and runs commands on the host (`ssm:SendCommand` with `AWS-RunShellScript` on instances tagged `component=host`, and reading their results); in prod it also reads and writes `/sereno/prod/deployed/<service>`, the commit of each service's last promoted release (created `none` by bootstrap, whose value Terraform then leaves alone); it trusts `release.yml` and `deploy-prod.yml` on `main`, and in staging also the drills `canary-drill.yml` and `migration-drill.yml`.
  - `sereno-artifacts-<account_id>`: releases (`releases/`) and staging's Caddy certificates (`caddy/`). Same hardening as the state bucket; it outlives staging sessions. Only `github-deploy` and the founder may write or delete under `releases/`; the hosts only read it.
  - `sereno-tfstate-recovery-<account_id>` in us-east-2: the state of `infra/envs/recovery`, with the state bucket's hardening and access (the founder and the two Terraform roles only), so a recovery reads and writes no state in us-east-1.
  - `sereno-artifacts-recovery-<account_id>` in us-east-2: S3 replication's copy of `releases/` and `config/` (and in staging `caddy/`), deletions included, for a recovery host ("Regional recovery" below). Same hardening, SSE-S3 like its source, no object lock. Releases reach it only through the role `sereno-artifacts-replication`, which S3 assumes for the artifacts bucket alone and which reads only those prefixes there and writes them only here; the bucket policy denies replicating to anyone else and writing or deleting releases to anyone but the founder, so `github-deploy` publishes to the primary only. Replication copies objects written after it was set up: objects already in the bucket then (in staging, releases older than this bucket) need S3 Batch Replication or a new release.
  - The release signing key, `alias/sereno-release-signing`: an AWS KMS ECC P-256 signing key (about USD 1 a month per account). Its policy lets only `github-deploy` and the founder sign, and only the founder disable or delete it, change its policy or move or delete its alias. Those denies are in the key policy, so they bind every other principal, `github-terraform-apply` with `AdministratorAccess` included. What they do not cover: an `AdministratorAccess` role can still act through IAM on everything outside the key, including the SSM public key and the artifacts bucket's policy. The public key is the SSM parameter `/sereno/<env>/release-signing/public-key`, and it is the hosts' trust root for releases: whoever can write that parameter decides which releases they accept.
  - The empty secret `sereno/<stack>/temporal/rotator-api-key` (see below).

The repository uses immutable OIDC subject claims, so the roles trust `repo:DavidZapataOh@37819456/sereno-web@1460251128:…`, not `repo:DavidZapataOh/sereno-web:…` (`gh api repos/DavidZapataOh/sereno-web/actions/oidc/customization/sub`). The OIDC roles must exist before any KMS key is created: key policies name them.

The state bucket does not exist before the first apply, so the first run in an account uses local state through an override file, then moves the state into the bucket:

```sh
cd infra/bootstrap
export AWS_PROFILE=sereno
env=staging   # management | staging | prod
account_id=…  # from `terraform -chdir=../organization output account_ids`, or `aws sts get-caller-identity` for management

printf 'terraform {\n  backend "local" {}\n}\n' > backend_override.tf
terraform init -reconfigure
terraform apply -var-file="$env.tfvars" -var="assume_role_arn=arn:aws:iam::$account_id:role/OrganizationAccountAccessRole"  # omit -var in management
rm backend_override.tf

cat > "$env.s3.tfbackend" <<EOF
bucket = "sereno-tfstate-$account_id"
assume_role = {
  role_arn = "arn:aws:iam::$account_id:role/OrganizationAccountAccessRole"
}
EOF
# In management, the file holds only the bucket line.
terraform init -migrate-state -backend-config="$env.s3.tfbackend"
rm terraform.tfstate terraform.tfstate.backup
```

Later runs only need `terraform init -reconfigure -backend-config="$env.s3.tfbackend"` before `plan` or `apply`. The `*.s3.tfbackend` files hold account IDs; git ignores them, and they are best kept outside the repository.

`organization` keeps its state in the management bucket:

```sh
terraform -chdir=infra/organization init -backend-config=bucket=sereno-tfstate-<management_account_id>
```

## GitHub

The repository is on GitHub Free, where private repositories have no environments and no branch protection, so the apply role is bound to `main` instead of an environment, and every secret is a repository secret. The trust boundary is therefore the repository's write access: whoever can push can push to `main`, whose `infra.yml` assumes the apply role, so write access is administrator access to prod; and any workflow on any branch can read every repository secret. Workflows request the token with `permissions: id-token: write` and assume the roles with `aws-actions/configure-aws-credentials`. Never grant `id-token: write` to `pull_request_target` or `workflow_run` workflows: they run trusted code paths on `main` with input from forks or other runs.

What the plan role can still read, since any pull request can assume it: everything `ReadOnlyAccess` allows except what `plan_denies` in `bootstrap/main.tf` denies: Caddy's certificates (`s3:GetObject`, `s3:GetObjectVersion` under `caddy/`); DynamoDB items (`GetItem`, `BatchGetItem`, `Query`, `Scan`, `GetRecords`, `PartiQLSelect`); CloudWatch Logs contents (`GetLogEvents`, `FilterLogEvents`, `StartQuery`, `GetQueryResults`, `StartLiveTail`, `GetLogObject`, `GetLogRecord`); RDS log files (`DownloadDBLogFilePortion`, `DownloadCompleteDBLogFile`); Run Command output (`ssm:GetCommandInvocation`, `ssm:ListCommandInvocations`); and EC2 consoles (`GetConsoleOutput`, `GetConsoleScreenshot`). That includes the Terraform state (identifiers and the Sentry DSN, ADR 0009), release archives, Lambda code and configuration, and resource metadata. It cannot read secret values, KMS-encrypted objects (documents) or decrypt anything, because `ReadOnlyAccess` grants neither `secretsmanager:GetSecretValue` nor `kms:Decrypt`. Combined with that trust boundary, this is accepted while the repository has a single author.

Repository secrets:

| Secret                        | Source                                                                                                                                                                                                                                                                                                                     |
| ----------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `VERCEL_API_TOKEN`            | Vercel token scoped to the team, so it can change every project of the team, production included; `production-checks.yml` also reads deployments with it and `rollback-web.yml` rolls production back                                                                                                                      |
| `TEMPORAL_CLOUD_API_KEY`      | Temporal Cloud API key with the account Admin role                                                                                                                                                                                                                                                                         |
| `SENTRY_AUTH_TOKEN`           | Sentry auth token                                                                                                                                                                                                                                                                                                          |
| `CLOUDFLARE_API_TOKEN`        | Cloudflare token that edits DNS of `sereno.finance` only                                                                                                                                                                                                                                                                   |
| `GRAFANA_OTLP_TOKEN`          | Grafana Cloud access policy token the staging Collector exports with                                                                                                                                                                                                                                                       |
| `GRAFANA_ALERTING_READ_TOKEN` | Token of a Grafana service account that only reads alert rules; staging sessions put it in `grafana/tokens` (`alerting_read_token`) for the API canary, `deploy-prod.yml` checks the prod rules with it before a release reaches the host, and `rollback-web.yml` confirms the web's fast burn with it before rolling back |
| `OTLP_BEARER_TOKEN_STAGING`   | Bearer token of staging's traces endpoint; the same value as the Vercel preview's `OTEL_EXPORTER_OTLP_HEADERS`                                                                                                                                                                                                             |
| `GRAFANA_SM_ACCESS_TOKEN`     | Synthetic Monitoring access token; staging sessions switch their API check with it                                                                                                                                                                                                                                         |
| `GRAFANA_READ_TOKEN`          | Viewer service account token `observability-staging.yml` queries Grafana with                                                                                                                                                                                                                                              |

Repository variables: `AWS_ACCOUNT_ID_STAGING`, `AWS_ACCOUNT_ID_PROD`, `SENTRY_DSNS_JSON`, `CLOUDFLARE_ZONE_ID`, `VERCEL_TEAM_ID`, `VERCEL_PROJECT_ID`, `GRAFANA_SM_URL` (the Synthetic Monitoring API of the stack's region), `GRAFANA_URL` (the stack, `https://<stack>.grafana.net`, also read by `observability-staging.yml`), `VERCEL_DRILL_PROJECTS` (the ids of the Vercel projects `rollback-web.yml` may roll back in a drill, separated by spaces), and `PROD_ENABLE_APPROVED` once prod is enabled (below).

Set each secret from a file, never from the command line: `gh secret set NAME < file`.

## Environments

`envs/prod` and `envs/staging` call `modules/platform`, which composes every module and writes the contract other code reads, under `/sereno/<stack>/` in SSM Parameter Store. Each keeps its state at `<env>.tfstate` in the account's state bucket and reads `bootstrap`'s outputs (artifacts bucket, rotator secret) from its state.

- `prod` has `enabled = false` until real users need it. Disabled, it creates only what costs nothing and serves the other stacks: the Sentry projects every stack reports to, and the Vercel `API_ORIGIN` of preview deployments (`https://api.staging.sereno.finance`). Enabled, it also sets the production `API_ORIGIN`, runs GuardDuty, CloudTrail and Access Analyzer, and emails `accounts@sereno.finance` when the database runs low on memory (confirm the subscription from the first email).
- Enabling prod takes two deliberate steps besides the reviewed change to `enabled = true` in `envs/prod/terraform.tfvars`, because every push to `main` is applied:
  - The IAM role `break-glass` must exist in the prod account. Prod's KMS keys deny every principal but that role, so enabled prod reads it, and the plan fails until it exists rather than creating keys nobody can manage.
  - The repository variable `PROD_ENABLE_APPROVED` must be `true` (`gh variable set PROD_ENABLE_APPROVED --body true`) before the change is merged. The apply job refuses a plan that enables prod without it, and keeps refusing every prod apply while prod is enabled and the variable is not `true`, so deleting it stops prod's applies.

  While prod is disabled, CI neither builds nor reads the rotation function's zip; it builds it once `enabled` is `true`.

  The host's units, configuration and deploy tooling (`infra/host`, `scripts/deploy/verify-artifact.sh`, `scripts/deploy/temporal-rollout.sh` and the jq filters) travel as one bundle, `config/host/<sha256>.json` in the artifacts bucket, which the apply uploads and cloud-init fetches and checks against the SHA-256 its user_data names (as it does the Collector's configuration under `config/otelcol/`); user_data keeps only the bootstrap, the environment files and the expiry backstop, well under EC2's 16 KB. So once prod is enabled any change to that tooling still replaces the prod host on the next apply: schedule such changes like a host replacement.

  After the first enabled apply and before the first deploy, run `infra/scripts/db-bootstrap.sh prod` once with the prod account's administrator credentials and the AWS CLI's `cli_history` off (the script refuses to run otherwise; it needs the AWS CLI with the Session Manager plugin, psql and jq): it creates the database's IAM login users (`app_api`, `app_worker`, `erasure`, `migrator`, `restore_validator`) and the extensions migrations need (`infra/scripts/db-bootstrap.sql`). Staging's `up` runs it every session.

- Database users: `migrator` owns the schema and applies migrations (`api migrate`); it is not `rds_superuser` and cannot create roles or untrusted extensions. Whatever needs more, an untrusted extension or a new user, goes into `infra/scripts/db-bootstrap.sql`, which runs as the RDS master user through `db-bootstrap.sh` and can run again at any time.
- The services' environment, `/etc/sereno/env` on the host, comes from `service_env` plus the database contract the host module adds (`DATABASE_HOST`, `DATABASE_PORT`, `DATABASE_NAME`; the units set `DATABASE_USER`). Services sign in to the database with IAM tokens; never put libpq's `PG*` variables (`PGPASSWORD`, `PGOPTIONS`, `PGSSLCERT`, ...) there, because the database driver reads them as defaults.
- `staging` is created and destroyed per session. Its Temporal namespace and service accounts live in `envs/staging-temporal`, which no session destroys, so the rotator key loaded by hand stays valid. The namespace and the rotator account carry `prevent_destroy` (in `modules/temporal`, so prod's too): to remove one on purpose, a reviewed change first deletes that `lifecycle` block, then `terraform destroy` runs, and the block comes back in the same change.

First run in a fresh pair of accounts, after `bootstrap`:

1. Apply `envs/staging-temporal`, then load the staging rotator key ("Temporal rotator key and first rotation" below).
2. Apply `envs/prod` (disabled) and store its DSNs for staging:

   ```sh
   dsns="$(mktemp)"
   terraform -chdir=infra/envs/prod output -json sentry_dsns >"$dsns" && gh variable set SENTRY_DSNS_JSON <"$dsns"
   rm -f "$dsns"
   ```

3. Build the rotation function: `infra/scripts/build-lambda.sh secret-rotation`.
4. Plan and apply `envs/staging`.

Locally, the provider tokens go from their files into the environment of a single command, never into the shell, the history or an argument. Ids are not secrets:

```sh
export AWS_PROFILE=sereno
export TF_VAR_assume_role_arn=arn:aws:iam::<account_id>:role/OrganizationAccountAccessRole
export TF_VAR_cloudflare_zone_id="$(cat ~/.config/sereno/cloudflare-zone-id)"
export TF_VAR_vercel_team_id="$(cat ~/.config/sereno/vercel-team-id)"         # prod
export TF_VAR_vercel_project_id="$(cat ~/.config/sereno/vercel-project-id)"   # prod
export TF_VAR_sentry_dsns="$(gh variable get SENTRY_DSNS_JSON)"               # staging

tf() {
  CLOUDFLARE_API_TOKEN="$(cat ~/.config/sereno/cloudflare-api-token)" \
  TEMPORAL_CLOUD_API_KEY="$(cat ~/.config/sereno/temporal-admin-api-key)" \
  SENTRY_AUTH_TOKEN="$(cat ~/.config/sereno/sentry-auth-token)" \
  VERCEL_API_TOKEN="$(cat ~/.config/sereno/vercel-api-token)" \
  terraform -chdir=infra/envs/<env> "$@"
}

tf init -reconfigure -backend-config=<env>.s3.tfbackend
tf plan -out=tfplan
tf show -json tfplan | infra/scripts/guard-destructive.sh -
tf apply tfplan
```

## Staging sessions

After that first run, staging comes up only when someone needs it, from the `staging` workflow on `main` (Actions, Run workflow, or `gh workflow run staging.yml -f action=up -f hours=4`):

- `up` (`hours` 1-8, 4 by default) checks the month's budget of 40 hours, opens a session in the ledger, applies `envs/staging`, tags the host with `sereno:expires-at`, loads the session's telemetry secrets (`grafana/tokens` and `telemetry/keys` from the repository secrets above, a new `telemetry/user-hash-key`) and a new `temporal/codec-key`, deploys the latest API release with `sereno-deploy` over SSM, waits for `https://api.staging.sereno.finance/healthz`, has the Collector read its secrets again, and backs up Caddy's certificates. Past the budget it runs only with a `reason`, which the ledger keeps. The clock starts when the session opens, before the apply, so the usable time is `hours` minus the time the apply and the deploy take. Running `up` on a live staging restarts its clock. If `up` fails before creating anything, it closes its session; once anything exists, the session stays open until `down` or its expiry.
- `down` backs up the certificates if the host still answers, revokes in Temporal Cloud every workers' API key stored in `sereno/staging/temporal/api-key` (with the rotator key, `infra/scripts/revoke-temporal-keys.sh`), destroys `envs/staging` and closes the session. Each step tolerates what is already gone; a key the revocation misses expires on its own within 75 days.
- On the host, a timer (`sereno-expiry`) reads the tag every five minutes and, once it has passed, backs up the certificates and powers off: the instance stops, ending its compute charge without depending on Actions. Every 6 hours the sweep runs `down` on a session past its expiry (the later of the host's tag and the ledger's open session), closes at its expiry a session whose `up` failed before creating anything, and opens an issue titled "Staging sweep failed" when it cannot. Between the expiry and the next sweep the database, keys and Elastic IP keep billing: at worst about 6 hours of them, about USD 0.30.
- Manual runs queue one behind the other and never cancel the one running, but GitHub keeps only one pending run per group: a third dispatch while one runs and one waits cancels the waiting one. Wait for a run to start before dispatching another. The sweep queues apart, so it never cancels a manual run.

The ledger is `s3://sereno-tfstate-<staging_account_id>/staging/ledger.jsonl`, one session per line (`up`, `down`, `expires`, `reason`); every write is conditional on the version read, so concurrent runs never lose a line. To see it and the month's hours:

```sh
export AWS_PROFILE=sereno AWS_REGION=us-east-1
ledger="$(mktemp)"
infra/scripts/in-account.sh staging -- infra/scripts/staging-ledger.sh show sereno-tfstate-<staging_account_id> >"$ledger"
infra/scripts/staging-hours.sh "$ledger" "$(date -u +%Y-%m)"
rm "$ledger"
```

The latest API release is the newest `s3://sereno-artifacts-<account_id>/releases/api/<commit>/api`, with its SHA-256 in `api.sha256` beside it (`infra/scripts/latest-release.sh`); drill builds, under `releases/api/drill-<commit>/`, never count.

Releases come from `.github/workflows/release.yml` on `main`, which the deploy workflows call (or run it by hand with a service and an environment). It builds `<service>` with `infra/host/build-release.sh`, fails if a release carries the fault-injection layer, writes an SPDX SBOM from `Cargo.lock` (every crate of the workspace, a superset of what the service links), writes the release statement `<service>.release` (one line: `<service> <version> <sha256>`), signs it with the environment's release key (`cosign sign-blob --key awskms:///alias/sereno-release-signing` with `scripts/deploy/signing-config.json`, which names no transparency log or certificate authority, so nothing about the release is published outside the account) and uploads `<service>.sha256`, `<service>.release`, `<service>.sigstore.json`, `<service>.spdx.json` and, last, `<service>` to `releases/<service>/<version>/`. The statement binds the bytes to their service and version, so a release copied under another service or version, or a drill build under its commit, does not verify. The version is the commit, or `drill-<commit>` for a staging-only drill build with Cargo features. With `check_reproducible` it builds twice without cache and fails unless both give the same bytes. `infra/scripts/full-cycle.sh` signs the releases it publishes the same way, with the founder's access, and verifies them before uploading. To check a release downloaded into `<dir>` before installing it (`openssl`, `python3` and `cmp` only, as on the hosts):

```sh
aws ssm get-parameter --name /sereno/<env>/release-signing/public-key --query Parameter.Value --output text >release-signing.pem
scripts/deploy/verify-artifact.sh api <version> <dir> release-signing.pem   # 0 verified, 1 not, 2 missing file
```

The tests of `verify-artifact.sh` (`bats scripts/deploy/test`) sign with cosign; to run them locally, install the release CI uses into a temporary directory:

```sh
bin="$(mktemp -d)"
curl -sSfL -o "$bin/cosign" https://github.com/sigstore/cosign/releases/download/v3.1.4/cosign-darwin-arm64
echo "9f9b8cd557cf2e5b3df3373a00baa005a86b02391e3e06dd0ce37b3a1533d3a4  $bin/cosign" | shasum -a 256 -c -
chmod +x "$bin/cosign"
PATH="$bin:$PATH" bats scripts/deploy/test
rm -r "$bin"
```

On the host, `sereno-deploy` installs releases (as root, over SSM). It downloads the binary, its statement and bundle into a private directory, checks the SHA-256 it is given and `sereno-verify-artifact` (`verify-artifact.sh`) against the environment's public key there, and installs from that directory to `/opt/sereno/<service>/<version>/`; it exits 3 when the release does not verify and 5 while another deploy runs. Each instance runs the version its link names (`/opt/sereno/api/8081`, `/opt/sereno/api/8082`, `/opt/sereno/worker/a`, `/opt/sereno/worker/b`), so a reboot starts what was serving.

- `sereno-deploy api <version> <sha256>` restarts the API port with weight 100 in `/etc/caddy/weights.env` on the release. Staging sessions deploy this way.
- `sereno-deploy worker <a|b> <version> <sha256>` installs a worker release on that slot and starts `sereno-worker@<slot>`, enabled so it starts at boot. Each slot polls as one version of the Worker Deployment `sereno-worker` (`TEMPORAL_DEPLOYMENT_NAME`), its Build ID the release's commit (`TEMPORAL_BUILD_ID`, from `build.env`, written beside the binary), with Worker Versioning on. Contract for the worker: `use_worker_versioning = true`, default behavior `Pinned` for short workflows; long-lived ones (weeks) start with the `AutoUpgrade` versioning override and use `patched()` for changes, so an old version drains in hours and its slot frees up (the Rust SDK 1.1 sets the behavior per worker or at start, not per workflow type); its telemetry carries `service.version = TEMPORAL_BUILD_ID`.
- `sereno-deploy install <api|worker> <version> <sha256>` only installs.
- `sereno-deploy migrate api <version>` applies an installed version's migrations (`api migrate`) as the `migrator` database user, in a transient systemd unit that reads `/etc/sereno/env` as `sereno-api@` does and runs under its own unprivileged user, under the deploy lock; it returns the migrations' exit status.
- `sereno-deploy canary api <version> <sha256>` installs and runs `sereno-canary`: it refuses to start unless the Collector runs, `unverified-figures` and `api-down` are Normal in Grafana and Caddy's live config agrees with `weights.env` on the idle port; then it starts the release on the idle port, waits up to 120 s for `/readyz`, sends it 10 % of the traffic for 10 minutes and 100 % for 15 (`weights.env` and `systemctl reload caddy`, which keeps open connections, each read back from Caddy's live config), and stops the old instance. Every minute the new instance must be active (and answer `/readyz`, which may fail one minute but not two in a row), and Grafana is checked again; from a phase's third minute Caddy's access log is judged (`canary-verdict.jq`: more than 1 % 5xx, or a p99 above twice the old release's and 50 ms, rolls back; a 5xx without an upstream counts against the new release; `text/event-stream` responses stay out of the latency; fewer than 20 requests without a 5xx is `INSUFFICIENT_TRAFFIC`, which goes on to the full phase, but a full phase that ends that way after a canary phase with normal traffic rolls back). Any failure, an error or a catchable signal puts all traffic back on the old instance and stops the new one. It prints `{"status": "PROMOTED"|"ROLLED_BACK"|"ROLLBACK_FAILED", "started_at", "finished_at", "rollback_seconds", "verdicts"}` and exits 0 only when promoted; `ROLLBACK_FAILED` means the old instance was not serving or Caddy would not take traffic back, so the new instance is left running for a person.
- `sereno-worker-rollout` (`scripts/deploy/temporal-rollout.sh`) rolls a worker version out with the Temporal CLI (pinned in cloud-init and checked by SHA-256) and the worker's own API key, whose namespace Write permission allows `SetWorkerDeploymentCurrentVersion` and `SetWorkerDeploymentRampingVersion` (Temporal Cloud's permissions reference), so no separate deployer key exists. `sereno-worker-rollout <build> <slot>` waits up to 2 minutes for the version to register and for the slot's restarted worker to poll each of its task queues (a Build ID deployed again was registered by its earlier worker), sends it 10 % of new workflows, checks every minute for 10 minutes that its slot runs and that Grafana's `worker-activity-failure-rate` does not fire for that build (`service_version`, `jq/version-healthy.jq`; another build's alert does not count), then makes it current. Any failure removes the ramp and stops the slot, unless the build turns out current (a switch whose answer was lost): then it is promoted and keeps its slot. Workflows that started on the build during the ramp stay pinned to it without a worker; the result counts them (`stranded`, `null` when the count failed), and any but 0 opens an issue (see "Stranded workflows" below). Every Temporal call is limited to 30 s. The first version of the deployment becomes current at once. `free-slot` names the slot a new version may take (its version neither current nor ramping, and drained, inactive or no longer polled: `jq/slot-free.jq`); `retire` stops slots whose version drained or never took workflows (inactive, or never registered); a version the CLI cannot read keeps its slot; `rollback` finishes a rollout killed mid-ramp (`/var/lib/sereno/worker-rollout.state`). With two slots, a version that still runs Pinned workflows holds its slot: until it drains, the next worker deploy fails at `slot`.
- `sereno-deploy rollback api` finishes a canary that was killed. SSM Run Command ends a command at its `executionTimeout`, or on cancel, with SIGKILL to its whole process group, which nothing can trap, so a canary run over SSM needs an `executionTimeout` of at least 45 minutes (27 of phases, 2 of readiness, up to about 30 s of checks each minute, and margin), and when it returns no result the pipeline runs this mode (it takes the deploy lock, also when run as `sereno-canary rollback`): it reads the ports from `/var/lib/sereno/canary.state` and, only if the old instance is active and answers `/readyz`, puts all traffic back on it, checks Caddy's live config and stops the new one. While that file exists, neither a canary nor a direct API deploy starts.

`.github/workflows/deploy-prod.yml` ships prod, once `PROD_ENABLE_APPROVED` is `true`, on every push to `main` that changes a service's inputs (what its binary is built from, listed in `scripts/deploy/changed-services.sh`). Its services deploy one after the other in one run (the API, then the worker), under one concurrency group, `deploy-prod`, that never cancels. Each service is compared with its deployed commit, `/sereno/prod/deployed/<service>` in SSM (`scripts/deploy/deployed-commit.sh`), which the run writes only after the canary promoted that service's release. A service ships when nothing was deployed yet or its inputs changed since; a commit that does not descend from the deployed one (a re-run of an older run) ships nothing, and the run's summary says why. GitHub keeps a single pending run per group and replaces it with a newer one; comparing with the deployed commit means the newer run ships the replaced run's changes too, while a skipped, failed or uncommented run never moves the base. For the API: `release.yml`; `scripts/deploy/assert-grafana-ok.sh unverified-figures api-down` (the canary's own gate, `grafana-alerts-ok.jq`, from the runner); over Run Command (`infra/scripts/ssm-run.sh` on the host `scripts/deploy/host-id.sh` reads from SSM), `sereno-deploy install`, then `sereno-deploy migrate`; then `scripts/deploy/canary-on-host.sh`, which runs `sereno-deploy canary` with a 45-minute `executionTimeout` and, when the canary gives no result, `sereno-deploy rollback api`. The canary step has 52 minutes, and a step after it runs `sereno-deploy rollback api` when it ended without a result (cut short by its limit, or a cancelled run). The run fails unless the canary's status is `PROMOTED`. The merged pull request gets the outcome, naming the stage that failed (checkout, release, credentials, gate, install, migrate, canary or record), and an issue opens when traffic may be left on the new release: `ROLLBACK_FAILED`, or no result and a rollback that failed. That issue is conservative: a rollback that exits 5 because the host's canary still holds the deploy lock (it outlived the step's limit and will finish, or roll back, on its own) also opens one; check `/var/lib/sereno/canary.state` on the host before acting.

For the worker, which ships only once `services/worker` exists and never while the API's job left traffic on a release nobody vouches for: its recorded workflow histories must replay on the new code (`cargo nextest run -p worker --test replay`, before `release.yml` builds it); `assert-grafana-ok.sh unverified-figures api-down` (`worker-activity-failure-rate` is judged per build by the rollout, so a failing old build never blocks its fix); over Run Command, `sereno-worker-rollout free-slot`, `sereno-deploy worker <slot>`, `sereno-worker-rollout <version> <slot>` (30-minute `executionTimeout`; a step after it runs `sereno-worker-rollout rollback` when it gave no result, whose own result joins the rollout's), then `/sereno/prod/deployed/worker` is recorded and `sereno-worker-rollout retire` stops the slots whose version drained. The pull request gets the outcome (stages checkout, release, credentials, gate, slot, install, rollout, record, retire), and an issue opens on `ROLLBACK_FAILED`, a rollout cut short that could not be finished, or workflows stranded on a rolled-back build (the comment and the issue give the count). `scripts/deploy/worker-drill.sh` proves the rollout against `temporal server start-dev` with the smoke worker (`infra.yml`'s `smoke` job runs it): a workflow Pinned to v1 stays on v1 while v2 is rolled back on its own alert and v3 becomes current, a new workflow runs on v3, no slot is overwritten while v1 serves the pinned one, and once it completes v1 drains and its slot stops.

`.github/workflows/canary-drill.yml` (run by hand; up to 2 staging hours and roughly an hour of Actions minutes across its jobs) proves a faulty release is rolled back: it publishes a drill build (`fault-injection`, version `drill-<commit>`), brings staging up for 2 hours through `staging.yml`, and `scripts/deploy/canary-drill.sh` writes `FAULT_5XX_RATIO=0.05` to `/etc/sereno/drill.env`, loads the API with `oha` at 50 requests a second and runs the canary. It passes only when the canary rolled the build back within 720 s of giving it traffic and Caddy's access log shows its 5xx for at most 600 s (`drill-timeline.jq`); the report is the run's artifact. Staging goes down whatever happened, and the run fails unless its state is empty afterwards. Staging needs a published API release for the drill's baseline.

`.github/workflows/migration-drill.yml` (run by hand; up to 2 staging hours and under an hour of Actions minutes) proves a schema change ships without downtime. It brings staging up through `staging.yml`, and `scripts/deploy/migration-drill.sh run` unpacks the drill's SQL (`tests/migration-drill`), its host side (`scripts/deploy/migration-drill-host.sh`) and the RDS CA bundle into `/run/sereno-migration-drill` on the host, installs the AL2023 PostgreSQL 18 client there and seeds `drill.drill_load` with a million rows. For 10 minutes `pgbench -n -c 8 -R 200 -L 1000 -T 600` writes to that table 200 times a second from the host, as `migrator` with an IAM token over `verify-full` TLS, while `oha` sends 200 requests a second to `https://api.staging.sereno.finance/readyz` from the runner, keeping every answer after the first minute with its timing (`--db-url`); 15 seconds after the first minute (the baseline), once the second run's connections are open, the host applies the drill's three migrations with `psql` and the application runner's session limits (lock timeout 3 s, statement timeout 10 min): a column with a constant default, a concurrent index and a backfill committing every 5,000 rows, each following the conventions in CONTRIBUTING. The drill passes only with no 5xx, every request answered, p99 under load and while the migrations ran below twice the first minute's, no answer while they ran taking a second or more (`slowest_ms_max`, which a lone retransmission stays under), pgbench exiting 0 at 190 transactions a second or more with no failed transaction, no aborted client and no transaction held up for a second (`-L 1000`: a lock on the table shows here, since `/readyz` never touches it), and the migrations done before the load ends (`jq/migration-drill.jq`). `migration-drill.sh credits`, with the read-only role, then adds how low the database's CPU credits went (CloudWatch `CPUCreditBalance` and `CPUSurplusCreditBalance` of `sereno-staging`): running out is data for moving to a larger class, not a failed drill. The token's password file lives only as long as each host step, the drill's schema and `/run/sereno-migration-drill` are removed at the end, the report is the run's artifact, and staging goes down whatever happened. The drill's migrations live outside `crates/store/migrations`, which is all the application embeds, touch only the `drill` schema, never reach `_sqlx_migrations`, and the host side refuses to run outside staging; the `migrations` workflow lints them with squawk like the application's.

Caddy's certificates live under `caddy/` in the same bucket; a new staging host restores them before Caddy starts, so sessions do not ask Let's Encrypt again.

`guard-destructive.sh` (a plan file, or `-` for stdin) exits 1 and lists the addresses when the plan deletes or replaces a database, KMS key or replica, DynamoDB table, S3 bucket, Elastic IP, Secrets Manager secret, Sentry project, Temporal namespace or service account, or backup vault or vault lock; it also fails on input that is not a plan. Run it before every prod apply and stop when it fails: changing such a resource on purpose is a reviewed migration, not a routine apply.

## Backups

`modules/backup` protects the database and the key store table with AWS Backup, in the vault `sereno-<stack>` (encrypted with the `db` key). Its plan has two rules: `continuous`, point-in-time recovery of the database for 7 days (AWS Backup then manages the instance's backup retention and window, which the database module ignores as drift), at 04:00 UTC, and `daily` at 05:00 UTC, a snapshot of both kept 7 days (night in Bogotá, an hour apart, away from RDS's Sunday 08:30 UTC maintenance window, which fails snapshot jobs too close to it). In prod the daily snapshots are also copied to `sereno-prod-recovery` in us-east-2 (encrypted with the `db` key's replica) and kept there 35 days, and `modules/storage` replicates the documents, deletions included, to `sereno-prod-documents-recovery-<account_id>` in us-east-2 (with the `objects` key's replica). Noncurrent versions expire 35 days after a deletion in both buckets, so an erased document leaves every copy within 35 days; the replicas are locked in S3 Object Lock compliance mode for those 35 days. Staging keeps one unlocked vault, which `down` destroys with its recovery points, and copies nothing to us-east-2, where it has no keys, except in a session brought up with `replicate` for the regional drill: its keys, documents, copies (kept 1 day, unlocked) and secrets then reach us-east-2 and go with `down`.

Prod locks both vaults with AWS Backup Vault Lock in compliance mode: retention between 7 and 35 days in `sereno-prod`, and between 35 and 40 days in `sereno-prod-recovery`. The maximums keep a misconfigured or manual backup from becoming an undeletable, long-lived cost. Three days after the first enabled apply the locks become immutable: from then on nobody, the account root included, can delete a recovery point before it expires, change a retention, remove a lock or delete a vault that holds recovery points, and a backup or copy job whose retention falls outside its vault's bounds fails. A backup started by hand in prod (`aws backup start-backup-job`, or a copy with `start-copy-job`) must therefore pass `--lifecycle DeleteAfterDays=<n>` within those bounds (7 to 35 in `sereno-prod`, 35 to 40 in `sereno-prod-recovery`): without it the recovery point never expires and the job fails. Review those numbers before enabling prod, as they cannot be corrected afterwards; the recovery points of a deleted database stay, and are billed, until they expire. An account dedicated to backups is not set up at launch.

DynamoDB tables are copied to another region only with AWS Backup's advanced DynamoDB features, which are on by default in accounts that created no backup vault before November 2021, as Sereno's did not. Before enabling prod, check that `aws backup describe-region-settings` (prod account, us-east-1) shows `"DynamoDB": true` under both `ResourceTypeOptInPreference` and `ResourceTypeManagementPreference`; otherwise the key store's copy jobs fail.

`.github/workflows/backup-checks.yml` (run by hand while prod is enabled; a few Actions minutes) proves the locks hold: in each vault it takes the newest completed recovery point of the database and of the key store table, and runs `scripts/recovery/assert-vault-immutable.sh <vault> <recovery-point-arn>` on each with `github-terraform-apply`. The script asks AWS Backup to delete the point and passes only if AWS refuses (`InvalidRequestException` or `AccessDeniedException`) with a message that names the vault lock, and the point is still there; any other refusal, an IAM denial included, fails. AWS's knowledge center quotes the message as `RecoveryPoint cannot be deleted or updated (Backup vault configured with Lock)` ([How do I delete my AWS Backup vault?](https://repost.aws/knowledge-center/backup-vault-delete-troubleshoot)), which the pattern matches, but the API reference documents none, so the pattern stays narrow until the first live run, whose full answer goes to the run's summary, pins the exact string. The script never asks while a vault is not locked in compliance mode (exit 4), where the point would really be deleted, and asks nothing during the lock's three grace days (exit 3; the workflow passes with a notice), so the first meaningful run is from the fourth day after the first enabled apply. Locally: `AWS_PROFILE=sereno infra/scripts/in-account.sh prod -- scripts/recovery/assert-vault-immutable.sh <vault> <recovery-point-arn>`.

Cost: AWS Backup charges no fee per vault, plan or lock, only storage and transfer. Database snapshots cost USD 0.095 per GB-month in each region: in prod, the 7 daily snapshots in `sereno-prod` (one full, then changes) and the 35 copies in `sereno-prod-recovery`; the copy's transfer to us-east-2 costs about USD 0.02 per GB changed. Point-in-time recovery itself is RDS's automated backup (AWS Backup only sets its retention), whose storage RDS does not charge up to the instance's provisioned storage (20 GB) per region; AWS does not document whether the snapshots AWS Backup takes draw on that allowance, so they are counted as charged. DynamoDB backups cost USD 0.10 per GB-month (the key store holds kilobytes), and the documents' replica S3 Standard storage plus USD 0.02 per GB replicated. That is roughly USD 0.30 a month per GB of data, about USD 1 a month at 3 GB; staging's backups last only a session.

### Restore tests

`modules/restore-testing` (prod only) restores the database once a month, on the 1st at 06:00 UTC: AWS Backup takes the latest continuous (point-in-time) recovery point of the last day from `sereno-prod`, never a daily snapshot, and restores it into a private `db.t4g.micro` named `awsbackup-restore-test-<random>`, in the database's subnets and security group, with IAM authentication. The copy gets RDS's default parameter group, not the database's: the validator only reads, so nothing it checks depends on those settings. The first drill must confirm that the 1-day selection window includes the continuous point (its recovery point is as old as continuous backup itself); if the test finds no eligible point, widen `selection_window_days`.

When the restore job completes, an EventBridge rule runs `sereno-restore-validator --job-id <job>` on the host through Run Command. The rule matches completed RDS restore jobs whose event carries `restoreTestingPlanArn`, as in AWS's sample: the account has one restore testing plan, and matching the field's presence does not depend on how the event writes the ARN (to confirm at the first drill). The host script runs the validator that `deploy-prod.yml` installed (`sereno-deploy install restore-validator <version> <sha256>`, built from the same commit as the API and installed once that commit's migrations succeeded) as a transient unit with the services' environment, signed in to the copy as `restore_validator`, which reads only the recovery marker, the migration history and the ledgers (amounts and days in clear, descriptions encrypted). The host may sign in as it only to restored copies, never to the database in use.

It measures RPO (the restore request minus the copy's last recovery marker) and RTO (the request until validation, budget 3,600 s), checks that the copy is at the release's latest migration and that everybody's ledger is whole up to its last transaction (each one is chained to the one before by a hash), reports `SUCCESSFUL` or `FAILED` with the measurements to AWS Backup (`PutRestoreValidationResult`, shown with the restore job) and exports `restore_rpo_seconds`, `restore_rto_seconds` and `restore_validation_passed` through the local Collector. Every run records `restore_validation_passed`, 0 when it fails before measuring. The product's RPO is at most five minutes of writes, which is what RDS point-in-time recovery restores to; the measured RPO adds the marker's 30-second interval, so its budget is 360 s (300 + 30 + 30 s of margin). The gauges are written once a month, so a panel or alert reads them with `last_over_time(restore_rpo_seconds[35d])` (likewise for the others), not the latest sample. AWS Backup deletes the copy as soon as the result is reported, or when the 2-hour validation window closes, so no test instance outlives its test.

Staging has no schedule. To prove the path in a session, start a restore of a staging recovery point by hand with the same metadata (`aws backup get-restore-testing-inferred-metadata` shows what a test would use), run `sereno-restore-validator --job-id <job>` on the host when it completes (it prints its verdict and measurements before reporting them; AWS Backup may refuse a validation result for a job no restore testing plan started), and delete the restored instance after: AWS Backup cleans up only the copies of restore tests.

Cost per test: USD 1.50 for the restore testing evaluation, plus the copy's life (the restore, typically under an hour, and the validation, about a minute) at USD 0.016 an hour for the `db.t4g.micro` and USD 0.115 per GB-month of its 20 GB gp3, about USD 0.02 an hour; about USD 1.52 a test, and a month, at most USD 1.54 if the copy lasts the whole 2-hour window. RDS charges no restore fee.

### Regional recovery

When us-east-1 is lost, `infra/envs/recovery` brings an environment back in us-east-2 from what already lives there: the latest daily copy of the database in `sereno-<env>-recovery`, the key store's copy beside it, the replicas of the `db`, `objects` and `keystore` keys (found by their aliases `alias/sereno/<purpose>`, which each replica carries), the replicas of the stack's secrets (`modules/secrets` keeps one in us-east-2 for every secret, in prod and in drill sessions), the documents' replica bucket and the artifacts replica (bootstrap's `sereno-artifacts-recovery-<account_id>`), which holds the releases and where the recovery host's files go. It creates a network, the database restored from the copy (encrypted with the `db` key's replica), the host and the environment's DNS records, reusing the modules the environment uses, under the name `sereno-<env>-recovery` because IAM names are global and the primary stack may still exist. With one zone and no global database the database comes back as of its last daily copy: up to a day of writes is lost when the region is (against corruption inside the region, point-in-time recovery restores to five minutes, "Restore tests" above). The budget is 4 hours from the loss to the API answering. A read replica in another region comes with the second zone.

The procedure runs from CI, with `github-terraform-apply`'s OIDC credentials taken from STS in us-east-2 (`configure-aws-credentials` with `aws-region: us-east-2`, as `region-drill.yml` does). The operator's local path (`AWS_PROFILE=sereno` through `in-account.sh`) resolves the account in AWS Organizations, which is served from us-east-1, so it serves drills only.

1. Remove the environment's A records (`api`, `auth`, `mcp`, `otel` under the stack's domain) in Cloudflare: the primary stack's state is in us-east-1 and cannot remove them.
2. Restore the key store's newest copy in `sereno-<env>-recovery` into a table named `sereno-keystore` in us-east-2: `aws backup start-restore-job --region us-east-2 --resource-type DynamoDB --iam-role-arn arn:aws:iam::<account_id>:role/sereno-<env>-backup --recovery-point-arn <arn> --metadata '{"targetTableName":"sereno-keystore","encryptionType":"KMS","kmsMasterKeyArn":"<alias/sereno/keystore in us-east-2>"}'`. The backup role carries AWS's restore policy for this. Terraform imports the table at the next step. The copy brings back the keys destroyed since it was made: destroy them again before anything is served, with `scripts/recovery/destroy-listed-keys.sh sereno-<env>-documents-recovery-<account_id> sereno-keystore us-east-2`. It reads who they are from `destroyed-keys/` in the documents' replica, which no restore takes back. The replica may lack whoever was listed in the last minutes before the loss, as S3 replicates most objects within 15 minutes and promises no limit: once us-east-1 answers, run it again with the list in `sereno-<env>-documents-<account_id>`. That bucket is also the one to use for a copy restored in us-east-1.
3. Apply `infra/envs/recovery` with `environment`, `recovery_point_arn` (the database copy's RDS snapshot ARN, `arn:aws:rds:us-east-2:…:snapshot:awsbackup:…`), `release_signing_public_key` (the PEM in `/sereno/<env>/release-signing/public-key`), and the namespace and DSNs the services use. Its state lives in bootstrap's `sereno-tfstate-recovery-<account_id>` in us-east-2 (`terraform init -backend-config=bucket=sereno-tfstate-recovery-<account_id> -backend-config=region=us-east-2`), hardened like the state bucket, so nothing in the procedure needs us-east-1.
4. Deploy the latest release on the new host (`sereno-deploy api <version> <sha256>` through `infra/scripts/ssm-run.sh` with `AWS_REGION=us-east-2`; `infra/scripts/latest-release.sh sereno-artifacts-recovery-<account_id> api` names it) and wait for `/readyz`. The host installs it from the artifacts replica. The recovery stack uploads the host's files to the replica under the same content-addressed `config/` keys the primary uses; a deletion of the same key in the primary while the recovery stack is up would replicate as a delete marker and hide that copy, which nothing does today.

What still lives only in us-east-1: the release signing key (the releases already published still verify with the public key, so the recovery runs the last signed release; new releases wait until the key is back), the Temporal rotator key (the workers' key stops rotating, and expires within 75 days) and the Terraform state of the primary stacks. Once us-east-1 is back, the primary stack must not be applied while the recovery stack holds the hostnames.

`scripts/recovery/region-drill.sh` measures it in staging. `run <out-dir>` needs a session brought up with `replicate` (`staging.yml` with `replicate: true`, or `TF_VAR_replicate=true` locally) and a release published after the artifacts replica exists. While us-east-1 answers it reads what the recovery needs from there (the session's contract, the release public key, the latest API release), writes a probe document, a probe key store item and a key listed as destroyed, waits until the probe, the list and the release are in their us-east-2 replicas, and backs up and copies the database and the key store to `sereno-staging-recovery`. Then it counts us-east-1 as lost and follows the procedure above touching only us-east-2 and Cloudflare (the recovery root's state included); everything must be done by the loss plus 14,400 s, and the apply is interrupted at that deadline. The recovery root is applied only from a saved plan that `jq/plan-guard.jq` passes: it may create, import and update in place, never delete or replace. It checks that `https://api.staging.sereno.finance/readyz` answers 200 from the recovery host that both probes came along and that the listed key is gone; `jq/region-rto.jq` judges the timeline. At worst a run takes about 70 minutes plus the budget. `teardown <out-dir>` destroys the recovery stack with the `recovery.tfvars.json` the run left (no secrets), from a saved destroy plan that must delete exactly the resources in the recovery state, and anything a failed run left in us-east-2; staging then goes `down`, which also drops the replicas and copies. `.github/workflows/region-drill.yml` runs all of it by hand, once a quarter (about 5 Actions hours and 7 staging hours): the teardown runs in its own job with new credentials, and the run passes only if staging is down and `infra/scripts/full-cycle.sh inventory` finds nothing tagged staging left in either region. It keeps the timeline and report as the run's artifact. Locally, with `AWS_PROFILE=sereno`, the script reaches the account like `full-cycle.sh`.

Cost: in prod the secrets' replicas, USD 0.40 a month each (7 secrets, USD 2.80 a month), and the key replicas already counted; the artifacts replica costs its storage (each release once more, about USD 0.023 per GB-month) and USD 0.02 per GB replicated, cents a month; nothing else waits in us-east-2 until a recovery. A drill costs its staging session plus the recovery stack for about an hour (a `db.t4g.small`, a `t4g.small`, an Elastic IP), under USD 1, and two snapshots kept a day.

## Stranded workflows

A worker rollout that rolled back (or `sereno-worker-rollout rollback`) reports `stranded`: the running workflows that started on the rolled-back build during its ramp. They stay Pinned to that build, whose slot is stopped, so they make no progress; the deploy opens an issue with the count (`null` or `unknown` when it could not be counted, which needs the same check). Reset them onto the current version: each restarts from its first workflow task on the bad build, keeping its history up to there, and is pinned to the good build in the same step (`temporal workflow reset` with `--type BuildId`, and its `with-workflow-update-options` subcommand). From a machine with the Temporal CLI and the namespace's API key (or on the host, where `sereno-worker-rollout` reads both):

```bash
bad=<rolled-back commit> good=<current commit>   # temporal worker deployment describe --name sereno-worker
query="TemporalWorkerDeploymentVersion = 'sereno-worker:$bad' AND ExecutionStatus = 'Running'"
temporal workflow count --query "$query"
temporal workflow reset --query "$query" --type BuildId --build-id "$bad" --reason "worker $bad rolled back" -y \
  with-workflow-update-options --versioning-override-behavior pinned \
  --versioning-override-deployment-name sereno-worker --versioning-override-build-id "$good"
temporal workflow count --query "$query"   # 0 once the batch is done
```

A workflow whose side effects on the bad build must not run twice needs a person's judgment first (cancel or terminate it instead). Close the issue once the count is 0.

## Observability

`envs/observability` holds the Grafana Cloud objects of both environments in the stack they share: per environment (`modules/observability`, one folder each) the six SLOs, the `slo-extra` and `cost` alert rules, the API's synthetic check and the dashboards; once for the stack the IRM escalation chains and integrations, their contact points (`founder-page`, `founder-notify`) and the notification policy tree. It has no AWS resources and keeps its state at `observability.tfstate` in the management account's bucket, which only the founder reads: the IRM integration URLs in it accept alerts from whoever holds them. It outlives staging's sessions, so SLO history does too.

- prod follows `enabled` in `envs/prod/terraform.tfvars`: disabled, its SLOs exist without alert rules, `slo-extra` is paused and there is no probe; enabled, it is probed and pages.
- staging's check exists disabled. `staging.yml` switches it on once the API answers and off before the destroy (`infra/scripts/synthetic-check.sh`), so the probes run only during sessions. Staging alerts always go to `founder-notify`.
- Burn-rate alerts are Grafana SLO's own: fast burn (`severity=page`) fires on 14.4x the budget rate over 5 minutes and 1 hour, or 6x over 30 minutes and 6 hours; slow burn (`severity=notify`) on 3x over 2 and 24 hours, or 1x over 6 and 72 hours.
- The web's fast burn in prod also sends the `repository_dispatch` event `web-slo-fast-burn` to `sereno-web` (`client_payload`: `alert`, `fired_at`, the first firing alert's start, and `url`, its rule), and repeats it every 4 hours while it fires. It can fire on the 6x over 6 hours condition, long after a deploy, so `rollback-web.yml`, which handles it, is idempotent: it confirms in Grafana that the burn fires (and takes its start from Grafana's firing alert), and rolls production back with Vercel's Instant Rollback only when the deployment it serves went live in the 6 hours before the burn started; otherwise, and while production is already rolled back, it only reports, on one open issue. A dispatch Grafana does not confirm changes nothing and only leaves the run's summary. A rollback pauses production deploys until a fixed deployment is promoted (the issue says how; `CONTRIBUTING.md`).
- Drills never touch production. Time the rollback by running `rollback-web.yml` by hand on a drill project (a Vercel project with at least two production deployments, listed in `VERCEL_DRILL_PROJECTS`) with `fired_at` set to when you start: `gh workflow run rollback-web.yml -f project=<drill project> -f fired_at="$(date -u +%Y-%m-%dT%H:%M:%SZ)"`; the run's summary gives the seconds. Time Grafana to GitHub with a test notification from a contact point like `github-web-rollback` whose event is `web-slo-drill` (Grafana's receivers test, `POST /api/alertmanager/grafana/config/api/v1/receivers/test`); `rollback-web.yml` only prints how long it took. The two together must stay within 300 s.
- `github-web-rollback`, the contact point that asks `sereno-web` to roll back when the web's SLO burns fast in prod, holds a GitHub token, so a script creates it outside Terraform; run it before the first apply, and again to rotate the token. The token is a fine-grained PAT with `Contents: write` on `sereno-web` only:

  ```sh
  GRAFANA_URL=https://shorthaddock1971.grafana.net GRAFANA_AUTH="$(cat ~/.config/sereno/grafana-terraform-token)" \
    infra/scripts/grafana-rollback-contact-point.sh <~/.config/sereno/github-rollback-token
  ```

- Dashboards, per environment with uid `sereno-<env>-<name>`: `Operations` (rate, errors and duration per service from span metrics and Caddy, the host's memory, CPU and disk, Temporal's oldest waiting task and activity failures), `SLO` (each SLO against its objective and its error budget), `Cost` (AI spend by model, business-initiated WhatsApp messages by category, the cost guard's refusals and overrides, the stack's free quota) and `Ledger`. The JSON lives in `modules/observability/dashboards`, without `id` and `uid`; Terraform sets the uid and the hidden variables (`env`, the data sources, the probed URL, the SLO list). To change a dashboard, edit it in Grafana, export it, remove `id` and `uid`, and replace the file. Infrastructure cost per component is in Cost Explorer and the AWS budgets.
- The `cost` rules: `cost-guard-hard-block` (notify) and `cost-guard-unavailable` (page) count the cost guard's refusals at the hard limit and with its counters down; `ai-spend-daily` notifies when 24 hours of AI spend pass the environment's threshold (`ai_daily_spend_alert_usd` in `main.tf`); `free-quota-80`, in prod's folder only, notifies when any Grafana Cloud Free allowance (active series, logs GB, traces GB) is more than 80 % used; synthetic executions publish no usage metric and stay bounded by the checks' frequency (about 47 % of the allowance), the point to move to Grafana Pro.
- Grafana does not see Sentry's quota, so Sentry itself notifies: by default it emails the organization's owners and billing members when 80 % of a category's monthly volume (errors, spans, attachments) is used, and again when it runs out (https://docs.sentry.io/product/notifications/#spend-notifications). Check it once, as the founder:
  1. Sentry → **Settings → Subscription → Manage Spend Notifications** (`https://sentry.io/orgredirect/organizations/sereno-kx/settings/billing/notifications/`): under **Subscription Consumption**, keep a threshold at **80 %** and save. The docs do not say whether the free Developer plan shows this page; without it the default 80 % notification still applies.
  2. **User Settings → Notifications**, the **Spend** row, cog wheel (`https://sentry.io/settings/account/notifications/quota/`): turn on every spend notification type with delivery by **email**.
- Sentry must store neither IP addresses nor the location it derives from them, which it does even with IP storage off (https://docs.sentry.io/security-legal-pii/scrubbing/server-side-scrubbing/#geographic-information): the privacy notice (`apps/web/src/app/datos/page.tsx`) names neither. The Terraform provider has no argument for them, so run this whenever a project is created; it replaces the project's advanced scrubbing rules:

  ```sh
  for project in sereno-web sereno-api sereno-worker; do
    jq -n '{scrubIPAddresses: true, relayPiiConfig: ({
        rules: {"0": {type: "anything", redaction: {method: "remove"}}},
        applications: {"$user.geo.**": ["0"]}
      } | tojson)}' |
      curl -fsS -X PUT -K <(printf 'header = "Authorization: Bearer %s"\n' "$(cat ~/.config/sereno/sentry-auth-token)") \
        -H 'Content-Type: application/json' -d @- "https://us.sentry.io/api/0/projects/sereno-kx/$project/" | jq '{slug, scrubIPAddresses, relayPiiConfig}'
  done
  ```

- `temporal-cloud`, the Metrics Endpoint scrape job that reads Temporal Cloud's OpenMetrics (only Sereno's namespaces and the metrics the dashboards read, once a minute), holds a Temporal Cloud API key, so a script creates it outside Terraform; run it once, and again to rotate the key. The key belongs to a Temporal Cloud service account with the Metrics Read-Only role; the Grafana token is an access policy token with `integration-management:read`, `integration-management:write` and `stacks:read`, and the stack's id is on its details page. The Connections API is the region's, `https://connections-api-<region>.grafana.net` with the stack's `regionSlug` (`prod-us-east-3`), not its cluster: the cluster's host answers 530:

  ```sh
  GRAFANA_CONNECTIONS_API_URL="$(cat ~/.config/sereno/grafana-connections-api-url)" GRAFANA_STACK_ID="$(cat ~/.config/sereno/grafana-stack-id)" \
  GRAFANA_CONNECTIONS_API_ACCESS_TOKEN="$(cat ~/.config/sereno/grafana-connections-token)" \
    infra/scripts/grafana-temporal-scrape-job.sh <~/.config/sereno/temporal-metrics-api-key
  ```

While a staging session runs, `observability-staging.yml` checks its telemetry with the scripts in `scripts/observability` (Grafana read token `GRAFANA_READ_TOKEN`, a Viewer service account):

- `pii-audit.sh --seed` sends a span full of the canaries in `crates/telemetry/tests/fixtures/pii-canaries.json` through the public endpoint, waits until Tempo has it, then searches the last 24 hours of staging's traces and logs for every forbidden key and canary pattern; it expects none.
- `slo-drill.sh <name>` breaks one SLO or alert rule on purpose (bad events to the host's Collector, or the API stopped for `api-availability` and `api-down`) and waits for its alert to fire: up to 7 minutes for an SLO (Grafana SLO's burn alerts wait a fixed 2 minutes after their 1-minute recording rules, and web-availability also waits for the span metrics' 60 s flush) and up to 6 minutes for `api-down` and `unverified-figures` (probes every 2 minutes from two regions, a 60 s evaluation and a 2-minute pending period). An alert still pending or firing from before is first left to resolve. The drills need the apply role, so they run only from a manual dispatch on main.
- `free-tier-fit.sh --since <epoch> --users <n>` projects the session's series, trace and log bytes and Sentry errors onto 1,000 users with prod's sampling against the free plans, and prints where each quota reaches 80 %.
- `trace-chain.sh web|whatsapp` checks one trace across every hop; it exits 2 while the entry has no route.

Plan and apply locally, with the tokens in the command's environment only:

```sh
export AWS_PROFILE=sereno
tf() {
  GRAFANA_AUTH="$(cat ~/.config/sereno/grafana-terraform-token)" \
  GRAFANA_SM_URL="$(cat ~/.config/sereno/grafana-sm-url)" \
  GRAFANA_SM_ACCESS_TOKEN="$(cat ~/.config/sereno/grafana-sm-token)" \
  terraform -chdir=infra/envs/observability "$@"
}
tf init -reconfigure -backend-config=bucket=sereno-tfstate-<management_account_id>
tf plan -out=tfplan
tf apply tfplan
```

## Manual secrets

From the repository root, write the value from a file, never from the command line, and tag when it expires (`YYYY-MM-DD`, or `never`):

```sh
export AWS_PROFILE=sereno AWS_REGION=us-east-1
infra/scripts/in-account.sh staging -- aws secretsmanager put-secret-value --secret-id sereno/staging/<key> --secret-string file://value
infra/scripts/in-account.sh staging -- aws secretsmanager tag-resource --secret-id sereno/staging/<key> --tags Key=expires-at,Value=YYYY-MM-DD
rm value
```

Every day `infra.yml` opens an issue for the manual secrets that expire within 14 days or have no `expires-at` tag: all of prod's while prod is enabled, and in staging only bootstrap's (the rotator key). Staging's session secrets (`temporal/codec-key`, `whatsapp/*`, `grafana/tokens`, `telemetry/*`) are created empty with each session and deleted with it. `up` loads the telemetry ones and a new codec key; the WhatsApp ones stay empty until a service needs them.

### Web traces

The web exports its traces from Vercel's servers straight to the stack's Collector at `https://otel.<domain>/v1/traces` (no Vercel trace drain). Prod's root sets `OTEL_EXPORTER_OTLP_TRACES_ENDPOINT` for preview deployments (staging) and, once enabled, for production. The bearer token is a sensitive Vercel variable set with the CLI, never through Terraform, with the value of the stack's `telemetry/keys` (`OTLP_BEARER_TOKEN_STAGING` for previews), written from a file:

```sh
printf 'Authorization=Bearer %s' "$(cat bearer-token)" > headers   # OTEL_EXPORTER_OTLP_HEADERS format: key=value
vercel env add OTEL_EXPORTER_OTLP_HEADERS preview --sensitive < headers
rm headers bearer-token
```

The endpoint is public. Caddy passes only `POST /v1/traces`, with bodies up to 5 MiB (the receiver's own limit), and the Collector answers 401 without the token. Neither Caddy's standard build nor the Collector limits request rates, so a flood of TLS handshakes or unauthenticated requests costs host CPU until it is blocked upstream; the Collector runs under its own memory limit and cannot reach instance metadata.

### Temporal rotator key and first rotation

1. Apply the stack's Temporal configuration (`envs/staging-temporal` for staging, `envs/prod` enabled for prod); it creates the service account `sereno-<stack>-key-rotator`, Namespace Admin of the stack's namespace only.
2. In Temporal Cloud, signed in with an account Admin, create an API key for that service account. Save the key (the bare token, no JSON) to a file and load it into `sereno/<stack>/temporal/rotator-api-key` as above, tagged with the key's expiry date.
3. Apply the stack's secrets. The rotation function runs on creation (`rotate_immediately`) and every 30 days, and writes the workers' key into `sereno/<stack>/temporal/api-key`. In prod this is the same apply as step 1, which runs before the rotator key is loaded, so that first rotation fails.
4. Rotate by hand once the rotator key is loaded; in prod this is required after step 2, since the rotation at creation failed: `infra/scripts/in-account.sh <stack> -- aws secretsmanager rotate-secret --secret-id sereno/<stack>/temporal/api-key`. Confirm that `sereno/<stack>/temporal/api-key` has an `AWSCURRENT` value (`aws secretsmanager describe-secret`, `VersionIdsToStages`).

Before the rotator key expires, repeat step 2 and load the new value; the rotation function reads it on its next run.
