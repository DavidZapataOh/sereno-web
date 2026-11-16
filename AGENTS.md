# Repository rules

pnpm + Turborepo + Cargo monorepo for Sereno, the personal and business finance service for independent workers in Colombia.

## Code

- Code, identifiers, file names, logs, commits and branches are in English. User-visible copy is in Colombian Spanish.
- Comments are minimal: only the why that the code cannot say (public API docs, invariants, links to the regulation). Never restate the code.
- No mocks, fake data, stubs or test hooks in production code. Test doubles only where the service's own documentation recommends them.
- Implement every external service the way its official documentation and reference repositories do, and link them in the PR. Read the docs before writing.
- Next.js: read `apps/web/node_modules/next/dist/docs/` before touching `apps/web`.
- Fiscal figures come only from the deterministic engine with their source. Never type one from memory.
- Dependencies: exact versions (no `^` or `~`; Rust `=x.y.z`), published at least 14 days before they are added. Justify each new one.
- Keep it simple, optimized and free of dead code and duplication.

## Git

- Conventional Commits (`feat:`, `fix:`, `refactor:`, `test:`, `ci:`, `docs:`, `chore:`).
- Work on a branch, open a PR, check the preview, get approval, then merge to `main`. Merging to `main` publishes the site.

## Commands

```bash
pnpm install --frozen-lockfile
pnpm format:check
pnpm audit --prod --audit-level high
pnpm turbo run lint typecheck test build
pnpm --filter web test:e2e

cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo nextest run --workspace --profile ci
cargo deny check
```

## Domain acronyms

Kept as-is in identifiers.

- UVT: Unidad de Valor Tributario, the tax unit that indexes Colombian tax thresholds.
- SMMLV: Salario Mínimo Mensual Legal Vigente, the monthly minimum wage.
- PILA: Planilla Integrada de Liquidación de Aportes, the monthly social security contribution filing.
- IBC: Ingreso Base de Cotización, the income on which social security is computed.
- ARL: Administradora de Riesgos Laborales, the occupational risk insurer.
- FSP: Fondo de Solidaridad Pensional, the pension solidarity fund contribution.
- NIT: Número de Identificación Tributaria, the tax identification number.
- DIAN: Dirección de Impuestos y Aduanas Nacionales, the Colombian tax authority.
- RUT: Registro Único Tributario, the taxpayer registry.
- CUFE: Código Único de Factura Electrónica, the unique code of an electronic invoice.
- UBL: Universal Business Language, the XML format of Colombian electronic invoices.
- ICS: iCalendar file format (.ics), used for deadline reminders.
