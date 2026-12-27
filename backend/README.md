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
- Argon2 for password hashing and JSON Web Tokens for bearer authentication

PostgreSQL is the reference production database. SQLite and MySQL are declared workspace targets only; they are not runtime-supported until their adapters, dialect migrations, and integration tests are implemented.

## Workspace layout

- `crates/domain/` — entities, value objects, domain rules, and domain errors; no transport or database dependencies.
- `crates/application/` — use cases, ports, authorization-aware orchestration, and transaction boundaries.
- `crates/infrastructure/` — SQLx repositories, database adapters, migrations, file storage, and external adapters.
- `crates/api/` — Axum routes, request/response DTOs, middleware, configuration, and executable entry point.

## Dependency direction

`api` and `infrastructure` depend inward on `application` and `domain`. Domain rules must not depend on Axum, SQLx, or MCP. Application services define ports; infrastructure implements them. The Go MCP server is a separate transport adapter and must call authenticated backend capabilities rather than reimplementing business rules.

## Authentication and API

- `POST /api/v1/auth/login` accepts `username` and `password`, returning a JWT bearer token valid for eight hours.
- Passwords are stored as Argon2 password hashes, never plaintext.
- `POST /api/v1/assets`, `GET /api/v1/assets`, and `GET /api/v1/assets/{id}` require `Authorization: Bearer <token>`.
- Asset registration is restricted to `admin` and `asset_manager`; other authenticated roles receive HTTP 403.
- Asset reads currently allow every authenticated role, but are constrained to assigned branches.
- The administrator role has global branch access. Other users require explicit rows in `user_branch_access`.
- The API reloads the user's active status and current role from PostgreSQL on every authenticated request. Disabling a user or changing their role therefore takes effect without waiting for JWT expiry.
- Liveness: `GET /health/live`.
- Readiness: `GET /health/ready` (checks the database).
- Versioned API health route: `GET /api/v1/health`.

### Required environment variables

Copy `.env.example` to `.env` and configure:

- `EFAM_DATABASE_URL` — PostgreSQL connection URL.
- `EFAM_JWT_SECRET` — unique random secret with at least 32 bytes.
- `EFAM_BOOTSTRAP_USERNAME` — initial administrator username (3–64 ASCII letters, digits, dot, underscore or hyphen).
- `EFAM_BOOTSTRAP_PASSWORD` — initial administrator password (at least 12 characters).
- `EFAM_BIND_ADDR` and `EFAM_DATABASE_MAX_CONNECTIONS` are optional runtime settings with defaults.

The initial administrator is inserted only when the normalized username does not already exist. Changing the bootstrap password environment variable does not reset an existing account's password. Provision credentials through a secret manager; never commit real values or share them in source control. JWT and password login must be served over TLS in deployed environments.

Example login request:

```http
POST /api/v1/auth/login
Content-Type: application/json

{
  "username": "admin",
  "password": "your-strong-password"
}
```

Use the returned token as a bearer token on protected asset endpoints.

## Authorization and deployment status

PostgreSQL migrations run automatically at API startup. Migration `0003_user_branch_access.sql` creates explicit user-to-branch grants. Administrators bypass branch grants; every other role receives only assets whose branch appears in its grants. The repository applies the branch predicate inside SQL queries, and inaccessible asset IDs are returned as not found.

Role enforcement covers asset registration (admin and asset_manager), administrator-only user and master-data administration, and branch-scoped reads and writes. User creation, role/status changes, password resets, branch grants, and self-service password changes are implemented with transactional audit records. Login rate limiting/lockout and comprehensive HTTP-level authorization integration tests remain outstanding. The latest backend CI run for commit `f4a1445` passed formatting, compilation, Clippy, and workspace tests; each subsequent change must be revalidated. Do not expose this API to untrusted users until the remaining controls are implemented and deployment security is reviewed.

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

The repository CI workflow runs these commands. A green CI run is required before treating the foundation as verified.

## Administrator APIs

All routes below require a valid bearer token and the current `admin` role:

- `GET /api/v1/admin/users?limit=50&offset=0`: list users (maximum page size 100).
- `GET /api/v1/admin/audit-events`: query the append-only audit log by target type/ID with bounded pagination.
- `POST /api/v1/admin/users`: create a user with a normalized username, a password of at least 12 characters, and one of the supported roles.
- `PATCH /api/v1/admin/users/{id}`: change role and/or active status. The API prevents self-lockout and prevents demoting or disabling the last active administrator.
- `PUT /api/v1/admin/users/{id}/password`: reset a user's password (minimum 12 characters).
- `GET /api/v1/admin/users/{id}/branches`: read the user's branch grants.
- `PUT /api/v1/admin/users/{id}/branches`: atomically replace the user's complete set of active-branch grants. Send `{"branch_ids":[]}` to revoke all grants.

Depreciation preview:
- `GET /api/v1/assets/{id}/depreciation-schedule?start_date=YYYY-MM-DD&rounding_scale=2` returns a non-posting financial straight-line schedule. Start date is explicit (no accounting convention is silently assumed); the schedule reconciles cumulative depreciation to cost less residual value, with the final period absorbing rounding differences. Tax depreciation and GL posting are separate future phases.

Asset transfers:
- `POST /api/v1/assets/{id}/transfer` moves an asset between branches for admin/asset_manager users only, requires grants to both branches, expected version, effective date and reason. The branch update and append-only transfer event are committed in one transaction.
- `GET /api/v1/assets/{id}/transfers` returns transfer history. Disposed and written-off assets cannot be transferred.

Asset lifecycle:
- `POST /api/v1/assets/{id}/lifecycle` supports `activate`, `start_maintenance`, and `complete_maintenance`. Each transition requires the expected asset version, effective date and reason; the database update and append-only lifecycle event are committed atomically. `GET /api/v1/assets/{id}/lifecycle` returns the scoped event history. A stale version returns HTTP 409.
- `POST /api/v1/assets/{id}/disposal/draft` creates a branch-scoped disposal/write-off draft for YER assets. It requires all scheduled depreciation periods ending on or before the disposal date to be posted, calculates carrying value from posted depreciation runs, and builds a balanced journal using category asset/accumulated-depreciation/gain/loss mappings. Positive proceeds debit the selected active asset (cash/bank) account; zero proceeds are treated as a write-off. The asset remains active until posting.
- `POST /api/v1/disposals/{id}/post` atomically posts the journal and changes asset status to `disposed` (positive proceeds) or `written_off` (zero proceeds). `POST /api/v1/disposals/{id}/cancel` voids a draft journal and preserves its audit trail. Posted disposals cannot be cancelled; a reversal workflow remains future work.
- Foreign-currency disposals are rejected until the approved FX-rate workflow is implemented.

Authenticated reference-data routes:
- `GET /api/v1/branches`: list active branches visible to the caller; non-admin users only see explicitly granted branches.
- `GET /api/v1/asset-categories`: list active asset categories.
- `POST /api/v1/admin/branches` and `POST /api/v1/admin/asset-categories`: create branch/category records.
- `PATCH /api/v1/admin/branches/{id}` and `PATCH /api/v1/admin/asset-categories/{id}`: activate/deactivate master data. Deactivation preserves existing asset references and prevents new asset registration against inactive records.

User creation, role/status changes, and branch-grant replacements write an audit event in the same database transaction. Passwords are stored as Argon2 hashes. Administrators have global branch visibility; all other roles require explicit branch grants. The current-role check runs against PostgreSQL on each authenticated request.

These endpoints are an initial administration foundation. `PUT /api/v1/auth/password` allows an authenticated user to change their own password after verifying the current password; it increments `auth_version` and writes an audit event in the same transaction, invalidating all existing sessions. Login throttling and comprehensive HTTP-level authorization integration tests remain outstanding.


The backend CI job provisions PostgreSQL 16 and runs an integration test that applies all versioned migrations, inserts representative user/branch/category/asset records, and verifies audit and lifecycle event immutability triggers.

## General ledger foundation

The general-ledger foundation is available in migration `0008_general_ledger.sql`:

- Chart of accounts with account types, parent accounts, control-account flag and active status.
- Non-overlapping fiscal periods with explicit open/closed state.
- Draft journal headers and multi-currency debit/credit lines, with functional-currency totals.
- Database-side posting validation: journal date must fall within an open fiscal period, at least two lines are required, debits must equal credits, and inactive accounts cannot be posted.
- Posted journal headers and lines are protected against mutation. Corrections are represented by a separate reversal journal in the next accounting workflow phase.

Initial API routes:
- `GET /api/v1/gl/accounts`
- `POST /api/v1/admin/gl/accounts` (admin)
- `GET /api/v1/gl/fiscal-periods`
- `POST /api/v1/admin/gl/fiscal-periods` (admin)
- `POST /api/v1/gl/journals` (admin/accountant; creates a balanced draft)
- `POST /api/v1/gl/journals/{id}/post` (admin/accountant)

This is the accounting foundation, not yet the complete fixed-asset posting integration. The asset acquisition, depreciation, disposal and write-off posting rules, reversal workflow, account mapping configuration, and financial reports remain subsequent phases. Fiscal periods are created explicitly; the system does not silently assume an accounting calendar.


### Fixed asset valuation report

- `GET /api/v1/reports/fixed-assets` returns a branch-scoped, as-of-date report with original cost, posted accumulated depreciation, and net book value. Filters include branch, category, status, and pagination. Page totals are grouped by transaction currency; the endpoint does not convert foreign currencies or calculate tax depreciation. Draft and cancelled depreciation runs are excluded, and an asset is valued at zero after a posted disposal/write-off date.


### Depreciation register

- `GET /api/v1/reports/depreciation-register` lists posted depreciation runs within a required inclusive period range. Optional filters include branch, category, and asset, with pagination. Each row includes its posted journal reference, period charge, and cumulative posted depreciation through that row's period end. Draft, voided, cancelled, and reversed journals are excluded. Period totals are grouped by transaction currency; no FX translation or tax depreciation is applied.
