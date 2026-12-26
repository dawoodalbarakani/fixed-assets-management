# Architecture overview

## Approved technology decisions

- Modular monolith for the initial release; no microservices or Kubernetes requirement.
- **Backend:** Rust stable, organized as a Cargo workspace with Axum/Tokio. Domain and application logic remain independent of transport and persistence.
- **MCP server:** Go using the official `github.com/modelcontextprotocol/go-sdk/mcp` SDK. It is a separate protocol adapter that calls the Rust backend through authenticated APIs; it does not access the database or duplicate business logic.
- **Web:** React + TypeScript.
- **Android:** React Native + Expo.
- **API:** REST under `/api/v1`, documented with OpenAPI 3.x.
- **Database:** PostgreSQL is the reference production engine. SQLite and MySQL require explicit dialect-aware migrations and independent integration tests.
- **Deployment:** On-premises Linux. Docker Compose may be used for packaging; Nginx may terminate TLS and route traffic.
- **Organization:** Single company with multiple branches, a unified general ledger, and branch/cost-centre dimensions.

## Backend workspace boundaries

- `domain`: entities, value objects, invariants, and domain errors; no framework or database dependencies.
- `application`: use cases, ports, orchestration, authorization-aware workflows, and transaction boundaries.
- `infrastructure`: SQLx repositories, database dialects, migrations, file storage, and external adapters.
- `api`: Axum routes, middleware, DTOs, and HTTP composition root.

Dependencies point inward. Transport handlers and background jobs delegate to application services. Repository adapters implement application-defined ports. Keep business rules out of HTTP handlers and database adapters.

## MCP boundary

The Go MCP server exposes only capabilities available to the authenticated caller. It calls the Rust backend API and inherits its authorization, branch scoping, validation, approvals, and audit behavior. It must not connect directly to PostgreSQL or independently calculate/commit financial transactions.

## Accounting invariants

- Functional currency: YER.
- Preserve transaction currency, exchange rate, rate date/source, and functional-currency amounts.
- Use exact decimal arithmetic for monetary values; do not use binary floating-point for posted amounts.
- Posted journals and historical asset transactions are immutable; corrections use reversal/correction records.
- Financial and tax depreciation books remain separate.
- Imported opening balances must reconcile to the approved cutover trial balance before posting.

## Delivery note

These are approved architectural decisions and scaffolding boundaries, not a claim that the services or database adapters are already implemented or tested.