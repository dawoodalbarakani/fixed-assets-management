# Rust backend

The backend is a Rust Cargo workspace implementing the EFAM modular monolith.

## Technology

- Rust stable toolchain
- Axum for HTTP routing
- Tokio for async runtime
- SQLx for database access and compile-time/query support where applicable
- Serde for serialization
- tracing for structured diagnostics
- rust_decimal for exact decimal arithmetic

PostgreSQL is the reference production database. SQLite and MySQL support must be implemented with explicit SQL dialect handling, migrations, and integration tests. A database is not considered supported until its integration suite passes.

## Workspace layout

- `crates/domain/` — entities, value objects, domain rules, and domain errors; no transport or database dependencies.
- `crates/application/` — use cases, ports, authorization-aware orchestration, and transaction boundaries.
- `crates/infrastructure/` — SQLx repositories, database adapters, migrations, file storage, and external adapters.
- `crates/api/` — Axum routes, request/response DTOs, middleware, and executable entry point.

## Dependency direction

`api` and `infrastructure` depend inward on `application` and `domain`. Domain rules must not depend on Axum, SQLx, or MCP. Application services define ports; infrastructure implements them. The Go MCP server is a separate transport adapter and must call authenticated backend capabilities rather than reimplementing business rules.

## Accounting requirements

Use `rust_decimal::Decimal` (or a proven exact-decimal representation) for money and rates. Never use `f32` or `f64` for posted accounting amounts. Keep financial and tax depreciation books separate. Posted journals and historical asset transactions are immutable; correct them through reversal/correction workflows.

## Development status

This directory currently contains the initial workspace scaffold. Runtime configuration, database connectivity, migrations, API handlers, and tests are to be implemented and verified in subsequent work.