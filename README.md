# Sereno

Monorepo of Sereno, the personal and business finance service for independent workers in Colombia, published at [sereno.finance](https://sereno.finance).

## Layout

| Path              | Contents                                                       |
| ----------------- | -------------------------------------------------------------- |
| `apps/web`        | Next.js site (landing, tax meter, data and tax calendar pages) |
| `crates/common`   | Shared Rust types (`Money`, `Currency`)                        |
| `services/api`    | Rust HTTP API (axum)                                           |
| `services/worker` | Rust background jobs (Temporal workflows)                      |

`DESIGN.md` and `PRODUCT.md` describe the visual system and the product. Repository rules are in [AGENTS.md](AGENTS.md) and [CONTRIBUTING.md](CONTRIBUTING.md).

## Commands

```bash
pnpm install --frozen-lockfile
pnpm --filter web dev                           # web app on http://localhost:3000
pnpm turbo run lint typecheck test build        # web checks
pnpm --filter web test:e2e                      # parity against production

cargo run -p api                                # API
cargo nextest run --workspace --profile ci      # Rust tests
```
