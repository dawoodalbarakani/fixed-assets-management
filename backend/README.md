# Rust backend

The backend is a Rust Cargo workspace implementing the EFAM modular monolith.

## Technology

- Rust stable toolchain
- Axum for HTTP routing
- Tokio for async runtime and graceful shutdown
- SQLx with PostgreSQL as the current reference connection pool
- Serde for serialization
- tracing for structured diagnostics
- rust_decimal for exact decimal arithmetic

PostgreSQL is the reference production database. SQLite and MySQL are declared workspace targets only; they are not runtime-supported until their adapters, dialect migrations, and integration tests are implemented.

## Workspace layout

- `crates/domain/` — entities, value objects, domain rules, and domain errors; no transport or database dependencies.
- `crates/application/` — use cases, ports, authorization-aware orchestration, and transaction boundaries.
- `crates/infrastructure/` — SQLx repositories, database adapters, migrations, file storage, and external adapters.
- `crates/api/` — Axum routes, request/response DTOs, middleware, configuration, and executable entry point.

## Dependency direction

`api` and `infrastructure` depend inward on `application` and `domain`. Domain rules must not depend on Axum, SQLx, or MCP. Application services define ports; infrastructure implements them. The Go MCP server is a separate transport adapter and must call authenticated backend capabilities rather than reimplementing business rules.

## Current foundation

- Environment configuration via `EFAM_BIND_ADDR`, `EFAM_DATABASE_URL`, and `EFAM_DATABASE_MAX_CONNECTIONS`.
- PostgreSQL connection pool with a bounded connection-acquisition timeout.
- Liveness: `GET /health/live`.
- Readiness: `GET /health/ready` (checks the database).
- Versioned API health route: `GET /api/v1/health`.
- Graceful shutdown on Ctrl+C and SIGTERM.

Copy the repository's `.env.example` to `.env` and set a valid local PostgreSQL connection URL. Do not commit real credentials.

## Accounting requirements

Use `rust_decimal::Decimal` (or a proven exact-decimal representation) for money and rates. Never use `f32` or `f64` for posted accounting amounts. Keep financial and tax depreciation books separate. Posted journals and historical asset transactions are immutable; correct them through reversal/correction workflows.

## Validation

From the `backend/` directory:

```bash
cargo fmt --all -- --check
cargo check --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

The repository CI workflow runs these commands. The scaffold has not yet been executed in this environment; a green CI run is required before treating the foundation as verified.
