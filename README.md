# EFAM — Enterprise Fixed Asset Management

Backend-first Fixed Asset Management platform for Yemen.

## Current architecture

- **Backend:** Rust modular monolith using Axum and Tokio.
- **Database:** PostgreSQL as the reference production engine; SQLite and MySQL are additional targets with explicit dialect migrations and integration tests.
- **API:** REST under `/api/v1`, specified with OpenAPI 3.x.
- **MCP server:** Go using the official Go SDK. It calls backend capabilities through authenticated service/API boundaries and does not own business rules or access the database directly.
- **Deployment:** On-premises Linux; Docker Compose and Nginx are deployment options.

The repository currently focuses on backend production readiness. The previous React web and Android application directories have been removed. A new Flutter Multiplatform client is planned after the backend production-readiness milestone, beginning with Flutter Web and retaining a shared architecture for Android, iOS and desktop targets.

## Repository layout

- `backend/` — Rust Cargo workspace: domain, application, infrastructure, and API crates.
- `backend/migrations/` — versioned database migrations.
- `mcp-server/` — Go MCP server; business rules remain in the Rust backend.
- `api/openapi/` — API contract.
- `docs/` — architecture, database, security, and product specifications.
- `deployments/` — on-premises deployment assets and runbooks.
- `scripts/` — development and operations scripts.

## Core constraints

- Single company with multiple branches; unified general ledger with branch and cost-centre dimensions.
- Functional currency: YER; retain transaction currency and exchange-rate provenance.
- Use exact decimal arithmetic for financial amounts.
- Financial and tax depreciation books remain separate.
- Posted journals and historical asset transactions are immutable; corrections use reversal/correction records.
- MCP tools must preserve authentication, authorization, branch scoping, approvals, validation, and audit logging.

## Backend quality gates

Before production release, validate migrations against supported database engines, authentication and authorization boundaries, accounting invariants, idempotency and concurrency, audit completeness, integration and regression tests, API contracts, operational observability, backup/restore procedures, and deployment rollback.

See [architecture overview](docs/architecture/overview.md), [security architecture](docs/architecture/security.md), and [backend guide](backend/README.md).
