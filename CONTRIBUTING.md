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

## Pull requests

- Link the official documentation and reference repositories of every external service you integrate.
- Never include personal data, credentials or fiscal figures typed by hand.
