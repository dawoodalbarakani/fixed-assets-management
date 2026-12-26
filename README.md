# EFAM — Enterprise Fixed Asset Management

Fixed Asset Management platform for Yemen.

## Technology stack

- **Backend:** Rust modular monolith using Axum and Tokio.
- **MCP server:** Go using the official Go SDK, `github.com/modelcontextprotocol/go-sdk/mcp`.
- **Web:** React + TypeScript.
- **Android:** React Native + Expo.
- **Database:** PostgreSQL as the reference production engine; SQLite and MySQL are additional targets with explicit dialect migrations and integration tests.
- **API:** REST under `/api/v1`, specified with OpenAPI 3.x.
- **Deployment:** On-premises Linux; Docker Compose and Nginx are deployment options.

## Repository layout

- `backend/` — Rust Cargo workspace: domain, application, infrastructure, and API crates.
- `mcp-server/` — Go MCP server. It calls backend application capabilities through authenticated service/API boundaries; it does not own business rules or access the database directly.
- `apps/web/` — web client.
- `apps/android/` — Android client.
- `api/openapi/` — API contract.
- `docs/` — architecture, database, security, and product specifications.
- `deployments/` — on-premises deployment assets and runbooks.

## Core constraints

- Single company with multiple branches; unified general ledger with branch and cost-centre dimensions.
- Functional currency: YER; retain transaction currency and exchange-rate provenance.
- Use exact decimal arithmetic for financial amounts.
- Financial and tax depreciation books remain separate.
- Posted journals and historical asset transactions are immutable; corrections use reversal/correction records.
- MCP tools must preserve authentication, authorization, branch scoping, approvals, validation, and audit logging.

See [architecture overview](docs/architecture/overview.md) and [backend guide](backend/README.md) for implementation boundaries.